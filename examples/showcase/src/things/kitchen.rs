//! The kitchen: boards, loaves, cheeses, onion strings, herb bundles, utensil rails and the churn.
//!
//! Each family here is registered by [`super::families`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].
//!
//! Food is soft, so the loaf is a cushion cut flat underneath and slashed across its crown,
//! and the cheese is a turned wheel with its rind eased round both edges. What hangs (the
//! onions, the herbs, the rail's ladle and skimmer) is drawn in the frame of a thing on a
//! wall: its back on `z = 0`, its hook at the top. A string of onions or a rail of tools is
//! not symmetric, so its footprint is the box round what it draws, centred.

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
    CapBevel, Collision, FaceSlots, Geometry, LoftStation, Pose, Profile2D, Socket, SocketSurface,
    Spine3D, ValidationError,
};
use ashlar_things::{Family, ParamRange, ParamSpec, StateSpec, ThingClass, ThingRequest};

use super::vessels::{
    DETAIL, Made, Plain, SCALE, along_el, bounds_of, box_el, draw, drum, merged, moved, prism,
    reach_of, section, state, torus, turn, turn_points, turned_el, upright_el,
};
use super::{Params, cube, rounded, shapes};

/// Every family of this file.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![
        Arc::new(Plain {
            id: "village:board",
            kind: "board",
            class: ThingClass::small(),
            params: BOARD_PARAMS,
            states: NO_STATES,
            variants: 4,
            tags: &["wood"],
            size: board_size,
            build: board,
            hook: None,
        }),
        Arc::new(Plain {
            id: "village:loaf",
            kind: "loaf",
            class: ThingClass::small(),
            params: LOAF_PARAMS,
            states: NO_STATES,
            variants: 6,
            tags: &["food"],
            size: loaf_size,
            build: loaf,
            hook: None,
        }),
        Arc::new(Plain {
            id: "village:cheese",
            kind: "cheese",
            class: ThingClass::small(),
            params: CHEESE_PARAMS,
            states: CHEESE_STATES,
            variants: 4,
            tags: &["food"],
            size: cheese_size,
            build: cheese,
            hook: None,
        }),
        Arc::new(Plain {
            id: "village:onion-string",
            kind: "onions",
            class: ThingClass::furniture(),
            params: ONION_PARAMS,
            states: NO_STATES,
            variants: 4,
            tags: &["food"],
            size: onions_size,
            build: onions,
            hook: Some(onions_hook),
        }),
        Arc::new(Plain {
            id: "village:herb-bundle",
            kind: "herbs",
            class: ThingClass::small(),
            params: HERB_PARAMS,
            states: NO_STATES,
            variants: 6,
            tags: &["food"],
            size: herbs_size,
            build: herbs,
            hook: Some(herbs_hook),
        }),
        Arc::new(Plain {
            id: "village:utensil-rail",
            kind: "utensils",
            class: ThingClass::furniture(),
            params: RAIL_PARAMS,
            states: NO_STATES,
            variants: 4,
            tags: &["tool"],
            size: rail_size,
            build: rail,
            hook: None,
        }),
        Arc::new(Plain {
            id: "village:butter-churn",
            kind: "churn",
            class: ThingClass::furniture(),
            params: DETAIL_ONLY,
            states: NO_STATES,
            variants: 3,
            tags: &["vessel"],
            size: churn_size,
            build: churn,
            hook: None,
        }),
    ]
}

/// Each slot this file's families wear, and the showcase material it is bound to; the rail's
/// `cast_iron` is the tools' and listed there.
pub const SLOTS: &[(&str, &str)] = &[
    ("crust", "showcase:crust"),
    ("rind", "showcase:cheese-rind"),
    ("paste", "showcase:cheese-paste"),
    ("onion", "showcase:onion-skin"),
    ("herb", "showcase:dried-herb"),
];

const NO_STATES: &[StateSpec] = &[];
const DETAIL_ONLY: &[ParamSpec] = &[SCALE, DETAIL];

// ---------------------------------------------------------------------------------------
// village:board
// ---------------------------------------------------------------------------------------

const BOARD_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([0.36, 0.48]),
        doc: "end to end, its handle included, metres",
    },
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.22, 0.28]),
        doc: "across, metres",
    },
    ParamSpec {
        name: "shape",
        range: ParamRange::Choice(&["paddle", "slab"]),
        doc: "a paddle with a handle and a hole to hang it by, or a plain slab",
    },
    SCALE,
    DETAIL,
];

/// A board's thickness.
const BOARD_T: f64 = 0.022;
/// A paddle's handle, out from the board.
const TAB: f64 = 0.10;

fn board_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    [params.float("length"), BOARD_T, params.float("width")]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn board(
    params: &Params,
    _request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let [l, t, w] = size;
    let light = merged(params);
    let paddle = params.choice("shape") == "paddle";
    let mut made = Made::default();
    let ends = FaceSlots::new().left("end_grain").right("end_grain");
    // The part of the board things stand on: all of a slab, a paddle less its handle.
    let (x0, x1) = (-l * 0.5, if paddle { l * 0.5 - TAB } else { l * 0.5 });
    if paddle {
        let r = 0.03;
        let steps = if light { 2 } else { 4 };
        let tab_half = 0.03;
        let arc = |centre: [f64; 2], radius: f64, from: f64, sweep: f64, count: u32| {
            (0..=count).map(move |k| {
                let a = from + sweep * f64::from(k) / f64::from(count);
                [centre[0] + radius * a.cos(), centre[1] + radius * a.sin()]
            })
        };
        // The board's plan in X/Z, counter-clockwise from its back left corner: the board
        // with rounded corners, and the handle out of its +X side, its end round.
        let mut plan: Vec<[f64; 2]> = Vec::new();
        plan.extend(arc([x0 + r, r], r, PI, FRAC_PI_2, steps));
        plan.extend(arc([x1 - r, r], r, PI * 1.5, FRAC_PI_2, steps));
        plan.push([x1, w * 0.5 - tab_half - 0.012]);
        plan.push([x1 + 0.014, w * 0.5 - tab_half]);
        plan.extend(arc(
            [l * 0.5 - tab_half, w * 0.5],
            tab_half,
            -FRAC_PI_2,
            PI,
            if light { 4 } else { 8 },
        ));
        plan.push([x1 + 0.014, w * 0.5 + tab_half]);
        plan.push([x1, w * 0.5 + tab_half + 0.012]);
        plan.extend(arc([x1 - r, w - r], r, 0.0, FRAC_PI_2, steps));
        plan.extend(arc([x0 + r, w - r], r, FRAC_PI_2, FRAC_PI_2, steps));
        let plan = super::vessels::clean(plan);
        // The outline is drawn in X/Z and extruded up Y, its edges eased round.
        let bevel = if light {
            CapBevel::chamfer(0.003)
        } else {
            CapBevel::fillet(0.004, 2)
        };
        let hole = drum(0.011, -0.01, t + 0.01, if light { 12 } else { 16 })
            .placed(Pose::at([l * 0.5 - tab_half, 0.0, w * 0.5]))
            .cut_material("end_grain");
        let solid = Geometry::extrude(plan, t)
            .with_cap_bevel(bevel)
            .subtract(hole);
        made.fine.push(box_el("board", solid, "furniture_inner"));
    } else {
        made.fine.push(
            box_el(
                "board",
                rounded([x0, 0.0, 0.0], [x1, t, w], 0.006, if light { 1 } else { 3 }),
                "furniture_inner",
            )
            .face_slots(ends),
        );
    }
    made.light.push(box_el(
        "board-light",
        rounded([-l * 0.5, 0.0, 0.0], [l * 0.5, t, w], 0.004, 1),
        "furniture_inner",
    ));
    made.coarse.push(box_el(
        "stand-in",
        cube([-l * 0.5, 0.0, 0.0], [l * 0.5, t, w]),
        "furniture_inner",
    ));
    made.sockets.push(Socket::surface(
        "top",
        Pose::at([(x0 + x1) * 0.5, t, w * 0.5]),
        SocketSurface::new([x1 - x0 - 0.06, w - 0.06]).clear(0.3),
    ));
    made.holds.push("top");
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:loaf
// ---------------------------------------------------------------------------------------

const LOAF_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "form",
        range: ParamRange::Choice(&["round", "long", "cob"]),
        doc: "a round loaf, a long one, or a tall cob",
    },
    ParamSpec {
        name: "size",
        range: ParamRange::Float([0.0, 1.0]),
        doc: "small to large within the form",
    },
    DETAIL,
];

/// `[across, high, deep]` of a loaf.
fn loaf_dims(params: &Params) -> [f64; 3] {
    let s = params.float("size");
    let lerp = |a: f64, b: f64| a + (b - a) * s;
    match params.choice("form") {
        "long" => [lerp(0.28, 0.34), lerp(0.08, 0.10), lerp(0.11, 0.13)],
        "cob" => [lerp(0.16, 0.20), lerp(0.11, 0.14), lerp(0.16, 0.20)],
        _ => [lerp(0.18, 0.24), lerp(0.09, 0.12), lerp(0.18, 0.24)],
    }
}

fn loaf_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    loaf_dims(params)
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn loaf(params: &Params, request: &ThingRequest, size: [f64; 3]) -> Result<Made, ValidationError> {
    let [a, h, d] = size;
    let light = merged(params);
    let long = params.choice("form") == "long";
    // A loft of rounded sections up from a base a little in from the widest, at the tin
    // line, over a crown that closes small. `(height, plan)` as shares of the loaf's.
    let rise: &[(f64, f64)] = if light {
        &[
            (0.0, 0.9),
            (0.15, 1.0),
            (0.6, 0.86),
            (0.9, 0.45),
            (1.0, 0.1),
        ]
    } else {
        &[
            (0.0, 0.9),
            (0.06, 0.98),
            (0.15, 1.0),
            (0.42, 0.95),
            (0.68, 0.8),
            (0.86, 0.56),
            (0.96, 0.28),
            (1.0, 0.08),
        ]
    };
    let round = if long { 2.6 } else { 2.0 };
    let count: u32 = if light { 12 } else { 24 };
    let mut rng = request.stream("crust");
    let stations: Vec<LoftStation> = rise
        .iter()
        .map(|&(y, plan)| {
            // The crust's own small swellings; on the axes it keeps its size.
            let noise: Vec<f64> = (0..count)
                .map(|k| {
                    if k % (count / 4) == 0 || light {
                        0.0
                    } else {
                        rng.range(-0.02, 0.0)
                    }
                })
                .collect();
            LoftStation::at_y(
                h * y,
                super::vessels::oblong([a * 0.5 * plan, d * 0.5 * plan], round, count, &noise),
            )
        })
        .collect();
    let mut body = Geometry::loft(stations);
    // How high the crust stands at a share `rho` of the way out from the middle.
    let crown = |rho: f64| -> f64 {
        let top = rise.iter().rposition(|(_, plan)| *plan >= rho).unwrap_or(0);
        let (y0, p0) = rise[top];
        let Some(&(y1, p1)) = rise.get(top + 1) else {
            return h * y0;
        };
        h * (y0 + (y1 - y0) * (p0 - rho) / (p0 - p1).max(1e-9))
    };
    // Slashes across the crown: shallow lens-shaped cuts, 4 mm into the crust.
    if !light {
        let count = if long { 4 } else { 3 };
        let mut rng = request.stream("slashes");
        let lean = rng.range(0.4, 0.8);
        for k in 0..count {
            let t = (f64::from(k) + 0.5) / f64::from(count) - 0.5;
            let cx = if long { t * a * 0.75 } else { t * a * 0.45 };
            let half = if long { d * 0.32 } else { d * 0.3 };
            let dir = if long {
                [lean.sin() * 0.5, lean.cos()]
            } else {
                [0.15, 1.0]
            };
            let norm = dir[0].hypot(dir[1]);
            let (ux, uz) = (dir[0] / norm, dir[1] / norm);
            let mut points = Vec::new();
            for j in 0..=4 {
                let s = -1.0 + 0.5 * f64::from(j);
                let width = 0.006 * (1.0 - s * s).max(0.0) + 0.0008;
                let (px, pz) = (cx + ux * s * half, uz * s * half);
                let rho = (px / (a * 0.5)).hypot(pz / (d * 0.5));
                let y = crown(rho);
                for side in [-1.0, 1.0] {
                    points.push([px - uz * width * side, y + 0.01, pz + ux * width * side]);
                    points.push([
                        px - uz * width * side * 0.3,
                        y - 0.004,
                        pz + ux * width * side * 0.3,
                    ]);
                }
            }
            body = body.subtract(Geometry::hull(points));
        }
    }
    let body = moved(body, Pose::at([0.0, 0.0, d * 0.5]));
    let mut made = Made::default();
    // A round loaf's crust is mapped round it, so it shows no seam where the faces meet.
    made.fine.push(if long {
        box_el("loaf", body, "crust")
    } else {
        turned_el("loaf", body, "crust")
    });
    made.light.push(box_el(
        "loaf-light",
        rounded([-a * 0.5, 0.0, 0.0], [a * 0.5, h, d], h * 0.45, 2),
        "crust",
    ));
    made.coarse.push(box_el(
        "stand-in",
        cube([-a * 0.45, 0.0, d * 0.05], [a * 0.45, h * 0.8, d * 0.95]),
        "crust",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:cheese
// ---------------------------------------------------------------------------------------

const CHEESE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "diameter",
        range: ParamRange::Float([0.20, 0.34]),
        doc: "across the wheel, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.08, 0.12]),
        doc: "metres",
    },
    DETAIL,
];

const CHEESE_STATES: &[StateSpec] = &[StateSpec {
    name: "cut",
    values: &["whole", "wedge"],
    default: "whole",
}];

fn cheese_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    let d = params.float("diameter");
    // The faces stand 2 mm proud at the middle.
    [d, params.float("height") + 0.002, d]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn cheese(
    params: &Params,
    request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let [d, h, _] = size;
    let h = h - 0.002;
    let light = merged(params);
    let r = d * 0.5;
    let f = 0.02_f64.min(h * 0.3);
    let steps = if light { 2 } else { 4 };
    // The wheel's meridian: a rind eased round both edges, the faces a little proud.
    let mut profile = vec![[0.0, 0.0], [r * 0.6, 0.0]];
    for k in 0..=steps {
        let a = -FRAC_PI_2 + FRAC_PI_2 * f64::from(k) / f64::from(steps);
        profile.push([r - f + f * a.cos(), f + f * a.sin()]);
    }
    profile.push([r, h * 0.5]);
    for k in 0..=steps {
        let a = FRAC_PI_2 * f64::from(k) / f64::from(steps);
        profile.push([r - f + f * a.cos(), h - f + f * a.sin()]);
    }
    profile.push([r * 0.6, h]);
    profile.push([0.0, h + 0.002]);
    let n = if light { 12 } else { 24 };
    let mut wheel = turn(profile, n);
    if state(request, CHEESE_STATES, "cut") == "wedge" {
        // A wedge out of the front right, toward +X and +Z, its faces the paste inside.
        let half = draw(request, "wedge", 20.0, 30.0).to_radians();
        let mid = FRAC_PI_2 * 0.5;
        let reach = r * 1.6;
        let wedge = Geometry::extrude(
            vec![
                [0.0, 0.0],
                [reach * (mid - half).cos(), reach * (mid - half).sin()],
                [reach * (mid + half).cos(), reach * (mid + half).sin()],
            ],
            h + 0.02,
        )
        .placed(Pose::at([0.0, -0.01, 0.0]))
        .cut_material("paste");
        wheel = wheel.subtract(wedge);
    }
    let at = |g: Geometry| moved(g, Pose::at([0.0, 0.0, r]));
    let mut made = Made::default();
    made.fine.push(turned_el("wheel", at(wheel), "rind"));
    made.light.push(turned_el(
        "wheel-light",
        at(turn(vec![[0.0, 0.0], [r, 0.0], [r, h], [0.0, h]], 12)),
        "rind",
    ));
    made.coarse
        .push(box_el("stand-in", at(prism(r * 0.95, 0.0, h, 6)), "rind"));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:onion-string
// ---------------------------------------------------------------------------------------

const ONION_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([0.45, 0.70]),
        doc: "the braid's length under its loop, metres",
    },
    ParamSpec {
        name: "count",
        range: ParamRange::Int([7, 11]),
        doc: "onions on the braid",
    },
    SCALE,
    DETAIL,
];

/// The twine loop the string hangs by: its radius and its wire.
const LOOP: f64 = 0.018;
const LOOP_WIRE: f64 = 0.0015;

/// One onion's meridian, root down and neck up, about its own centre.
fn onion_profile(r: f64, light: bool) -> Vec<[f64; 2]> {
    if light {
        vec![
            [0.0, -r * 1.02],
            [r * 0.7, -r * 0.75],
            [r, -r * 0.05],
            [r * 0.55, r * 0.8],
            [r * 0.12, r * 1.2],
            [0.0, r * 1.2 + 0.025],
        ]
    } else {
        vec![
            [0.0, -r * 1.06],
            [r * 0.1, -r * 0.98],
            [r * 0.62, -r * 0.82],
            [r * 0.92, -r * 0.4],
            [r, 0.0],
            [r * 0.86, r * 0.45],
            [r * 0.5, r * 0.85],
            [r * 0.14, r * 1.18],
            [0.006, r * 1.2 + 0.012],
            [0.0025, r * 1.2 + 0.03],
            [0.0, r * 1.2 + 0.032],
        ]
    }
}

/// A string of onions laid out in its own frame, then centred on its footprint.
struct OnionLayout {
    /// Each onion: its pose and radius.
    onions: Vec<(Pose, f64)>,
    /// The braid's spine, top to bottom.
    braid: [[f64; 3]; 4],
    /// The loop's centre.
    ring: [f64; 3],
    size: [f64; 3],
}

/// The braid's radius.
const BRAID: f64 = 0.008;

fn onion_layout(params: &Params, request: &ThingRequest) -> OnionLayout {
    let length = params.float("length");
    let count = u32::try_from(params.int("count").clamp(7, 11)).unwrap_or(9);
    let mut rng = request.stream("onions");
    let top = length + LOOP * 2.0 + LOOP_WIRE;
    let sway = rng.range(0.015, 0.03);
    let braid = [
        [0.0, length, 0.0],
        [sway, length * 0.66, 0.0],
        [-sway, length * 0.33, 0.0],
        [0.0, 0.05, 0.0],
    ];
    // In pairs either side of the braid, the lowest one alone at the foot.
    let mut onions = Vec::new();
    let pairs = count / 2;
    for k in 0..count {
        let pair = k / 2;
        let side = if k % 2 == 0 { -1.0 } else { 1.0 };
        let r = rng.range(0.030, 0.040);
        let tilt = rng.range(20.0, 35.0).to_radians();
        let lone = k + 1 == count && count % 2 == 1;
        let y = if lone {
            0.05 + r * 0.2
        } else {
            0.10 + (length - 0.16) * (1.0 - f64::from(pair) / f64::from(pairs.max(1)))
        };
        let x = if lone { 0.0 } else { side * (r * 0.9 + BRAID) };
        let turn_by = if lone { 0.0 } else { -side * tilt };
        let pose = Pose::at([x, y, rng.range(-0.008, 0.008)])
            .rotated(DQuat::from_rotation_z(turn_by) * DQuat::from_rotation_y(rng.range(0.0, TAU)));
        onions.push((pose, r));
    }
    let ring = [0.0, length + LOOP, 0.0];
    let mut points: Vec<DVec3> = Vec::new();
    for (pose, r) in &onions {
        points.extend(turn_points(&onion_profile(*r, false), 16, *pose));
    }
    for p in &braid {
        let p = DVec3::from_array(*p);
        points.push(p - DVec3::splat(BRAID));
        points.push(p + DVec3::splat(BRAID));
    }
    points.push(DVec3::new(-LOOP - LOOP_WIRE, top, -LOOP_WIRE));
    points.push(DVec3::new(LOOP + LOOP_WIRE, top, LOOP_WIRE));
    let [lo, hi] = bounds_of(points);
    // Centre it across, and stand its back on the wall.
    let shift = DVec3::new(-(lo.x + hi.x) * 0.5, -lo.y.min(0.0), -lo.z);
    let move_by = Pose::at(shift.to_array());
    OnionLayout {
        onions: onions
            .into_iter()
            .map(|(pose, r)| (move_by.compose(pose), r))
            .collect(),
        braid: braid.map(|p| (DVec3::from_array(p) + shift).to_array()),
        ring: (DVec3::from_array(ring) + shift).to_array(),
        size: [hi.x - lo.x, hi.y + shift.y, hi.z - lo.z],
    }
}

fn onions_size(params: &Params, request: &ThingRequest) -> [f64; 3] {
    onion_layout(params, request).size
}

fn onions_hook(params: &Params, request: &ThingRequest) -> [f64; 3] {
    let ring = onion_layout(params, request).ring;
    [ring[0], ring[1] + LOOP - LOOP_WIRE, ring[2]]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn onions(
    params: &Params,
    request: &ThingRequest,
    _size: [f64; 3],
) -> Result<Made, ValidationError> {
    let layout = onion_layout(params, request);
    let light = merged(params);
    let n = if light { 8 } else { 16 };
    let bulbs: Vec<Geometry> = layout
        .onions
        .iter()
        .map(|(pose, r)| moved(turn(onion_profile(*r, light), n), *pose))
        .collect();
    let [a, b, c, e] = layout.braid;
    let braid = shapes::rope(
        Spine3D::cubic_bezier(a, b, c, e, if light { 8 } else { 16 }),
        BRAID,
        if light { 4 } else { 6 },
    );
    let ring = Geometry::sweep_closed(
        section(LOOP_WIRE, 4),
        (0..12)
            .map(|k| {
                let t = TAU * f64::from(k) / 12.0;
                [
                    layout.ring[0] + LOOP * t.cos(),
                    layout.ring[1] + LOOP * t.sin(),
                    layout.ring[2],
                ]
            })
            .collect::<Vec<_>>(),
    );
    let mut made = Made::default();
    made.fine
        .push(box_el("onions", Geometry::union_all(bulbs), "onion"));
    made.fine
        .push(along_el("braid", braid.union(ring), "twine"));
    made.light.push(box_el(
        "onions-light",
        Geometry::union_all(layout.onions.iter().map(|(pose, r)| {
            moved(
                turn(vec![[0.0, -r], [*r, 0.0], [r * 0.2, *r], [0.0, *r]], 12),
                *pose,
            )
        })),
        "onion",
    ));
    let [lo, hi] = bounds_of(layout.onions.iter().map(|(pose, _)| pose.translation));
    made.coarse.push(box_el(
        "stand-in",
        cube(
            [lo.x - 0.02, lo.y - 0.02, lo.z.max(0.0) + 0.005],
            [hi.x + 0.02, layout.ring[1], hi.z + 0.02],
        ),
        "onion",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:herb-bundle
// ---------------------------------------------------------------------------------------

const HERB_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([0.22, 0.28]),
        doc: "the sprigs' fall under the tie, metres",
    },
    ParamSpec {
        name: "spread",
        range: ParamRange::Float([0.045, 0.06]),
        doc: "how far the sprigs splay from the middle at their widest, metres",
    },
    SCALE,
    DETAIL,
];

/// The tie's radius.
const HERB_TIE: f64 = 0.016;
/// Sprigs in a full bundle, and the sides of each one's section.
const SPRIGS: usize = 7;
const SPRIG_SIDES: u32 = 6;

/// A bundle of herbs laid out in its own frame, then moved onto its footprint.
struct HerbLayout {
    /// Each sprig: its stations' frames and their ragged sections.
    sprigs: Vec<Vec<(Pose, Vec<[f64; 2]>)>>,
    /// The cut stalks over the tie.
    stalks: Vec<[[f64; 3]; 2]>,
    /// The tie's height and the loop's centre.
    tie: f64,
    ring: [f64; 3],
    /// What moves the bundle onto its footprint, and the footprint.
    shift: DVec3,
    size: [f64; 3],
}

fn herb_layout(params: &Params, request: &ThingRequest) -> HerbLayout {
    let length = params.float("length");
    let spread = params.float("spread");
    let mut rng = request.stream("herbs");
    let tie = length;
    // Sprigs hang from the tie and splay, each a ragged leafy spray, widest two thirds down.
    let mut sprigs = Vec::new();
    for k in 0..SPRIGS {
        #[allow(clippy::cast_precision_loss, reason = "seven")]
        let a = TAU * k as f64 / SPRIGS as f64 + rng.range(-0.3, 0.3);
        let (c, sn) = (a.cos(), a.sin());
        let reach = spread * rng.range(0.6, 0.85);
        let fall = length * rng.range(0.82, 1.0);
        let width = rng.range(0.016, 0.024);
        let at = |t: f64| -> DVec3 {
            // Out from the tie and down, the splay easing off as it falls.
            let out = HERB_TIE * 0.5 + reach * (t * (2.0 - t));
            DVec3::new(out * c, tie - fall * t, out * sn)
        };
        let stations: Vec<(Pose, Vec<[f64; 2]>)> =
            [(0.0, 0.006), (0.3, 0.65), (0.68, 1.0), (1.0, 0.15)]
                .iter()
                .map(|&(t, share)| {
                    let (p, next) = (at(t), at((t + 0.02).min(1.0)) - at((t - 0.02).max(0.0)));
                    let station = LoftStation::frame(
                        p.to_array(),
                        next.to_array(),
                        [c, 0.0, sn],
                        Profile2D::circle(0.01, 4),
                    );
                    let r = (width * share).max(0.003);
                    let ragged: Vec<[f64; 2]> = (0..SPRIG_SIDES)
                        .map(|j| {
                            let b = TAU * f64::from(j) / f64::from(SPRIG_SIDES);
                            // Flattened across the spray, and ragged at its edges.
                            let r = r * (1.0 - rng.range(0.0, 0.3));
                            [r * b.cos(), r * 0.55 * b.sin()]
                        })
                        .collect();
                    (station.pose, ragged)
                })
                .collect();
        sprigs.push(stations);
    }
    let stalk_top = tie + rng.range(0.04, 0.08);
    let stalks: Vec<[[f64; 3]; 2]> = (0..6)
        .map(|k| {
            let a = TAU * f64::from(k) / 6.0 + rng.range(-0.3, 0.3);
            let at = HERB_TIE * 0.6 * rng.range(0.3, 1.0);
            let (x, z) = (at * a.cos(), at * a.sin());
            let lean = rng.range(-0.01, 0.01);
            let top = stalk_top - rng.range(0.0, 0.015);
            [[x, tie - 0.03, z], [x + lean, top, z + lean * 0.5]]
        })
        .collect();
    let ring = [0.0, stalk_top + 0.012, 0.0];
    let mut points: Vec<DVec3> = Vec::new();
    for sprig in &sprigs {
        for (pose, ragged) in sprig {
            points.extend(
                ragged
                    .iter()
                    .map(|[x, y]| pose.transform_point(DVec3::new(*x, *y, 0.0))),
            );
        }
    }
    points.push(DVec3::new(-HERB_TIE - 0.004, tie, -HERB_TIE - 0.004));
    points.push(DVec3::new(HERB_TIE + 0.004, tie, HERB_TIE + 0.004));
    points.push(DVec3::new(
        -LOOP - LOOP_WIRE,
        ring[1] + LOOP + LOOP_WIRE,
        -LOOP_WIRE,
    ));
    points.push(DVec3::new(LOOP + LOOP_WIRE, ring[1], LOOP_WIRE));
    let [lo, hi] = bounds_of(points);
    let shift = DVec3::new(-(lo.x + hi.x) * 0.5, -lo.y.min(0.0), -lo.z);
    HerbLayout {
        sprigs,
        stalks,
        tie,
        ring,
        shift,
        size: [hi.x - lo.x, hi.y + shift.y, hi.z - lo.z],
    }
}

fn herbs_size(params: &Params, request: &ThingRequest) -> [f64; 3] {
    herb_layout(params, request).size
}

fn herbs_hook(params: &Params, request: &ThingRequest) -> [f64; 3] {
    let layout = herb_layout(params, request);
    let [x, y, z] = layout.ring;
    (DVec3::new(x, y + LOOP - LOOP_WIRE, z) + layout.shift).to_array()
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn herbs(
    params: &Params,
    request: &ThingRequest,
    _size: [f64; 3],
) -> Result<Made, ValidationError> {
    let light = merged(params);
    let layout = herb_layout(params, request);
    let place = Pose::at(layout.shift.to_array());
    let at = |g: Geometry| moved(g, place);
    // Set dressing keeps four sprigs, each a plain hexagon inside the full one's section.
    let sprigs: Vec<Geometry> = layout
        .sprigs
        .iter()
        .take(if light { 4 } else { SPRIGS })
        .map(|sprig| {
            Geometry::loft(sprig.iter().map(|(pose, ragged)| {
                let section = if light {
                    let r = ragged
                        .iter()
                        .map(|p| p[0].hypot(p[1] / 0.55))
                        .fold(f64::INFINITY, f64::min)
                        * 0.95;
                    Profile2D::polygon((0..5).map(|j| {
                        let b = TAU * f64::from(j) / 5.0;
                        [r * b.cos(), r * 0.55 * b.sin()]
                    }))
                } else {
                    Profile2D::polygon(ragged.clone())
                };
                LoftStation::new(*pose, section)
            }))
        })
        .collect();
    let stalks: Vec<Geometry> = layout
        .stalks
        .iter()
        .take(if light { 3 } else { 6 })
        .map(|[a, b]| Geometry::sweep(section(0.0018, 4), [*a, *b]))
        .collect();
    let mut twine = vec![torus(HERB_TIE + 0.001, 0.0015, layout.tie, 12, 4)];
    if !light {
        twine.push(torus(HERB_TIE + 0.0005, 0.0015, layout.tie - 0.012, 12, 4));
    }
    let [rx, ry, rz] = layout.ring;
    let ring_geometry = Geometry::sweep_closed(
        section(LOOP_WIRE, 4),
        (0..12)
            .map(|k| {
                let t = TAU * f64::from(k) / 12.0;
                [rx + LOOP * t.cos(), ry + LOOP * t.sin(), rz]
            })
            .collect::<Vec<_>>(),
    );
    let mut made = Made::default();
    made.fine
        .push(box_el("leaves", at(Geometry::union_all(sprigs)), "herb"));
    made.fine.push(along_el(
        "stalks",
        at(super::union(stalks).expect("stalks")),
        "herb",
    ));
    made.fine.push(along_el(
        "twine",
        at(super::union(twine).expect("a wrap").union(ring_geometry)),
        "twine",
    ));
    let tie = layout.tie;
    made.light.push(turned_el(
        "leaves-light",
        at(turn(
            vec![
                [0.0, tie * 0.1],
                [0.03, tie * 0.35],
                [HERB_TIE, tie],
                [0.0, tie + 0.03],
            ],
            12,
        )),
        "herb",
    ));
    made.coarse.push(box_el(
        "stand-in",
        at(cube([-0.02, tie * 0.2, -0.02], [0.02, tie, 0.02])),
        "herb",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:utensil-rail
// ---------------------------------------------------------------------------------------

const RAIL_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([0.60, 0.90]),
        doc: "the rail's length, finials included, metres",
    },
    SCALE,
    DETAIL,
];

/// A rail's height and depth: it hangs its tools within these.
const RAIL_H: f64 = 0.45;
const RAIL_D: f64 = 0.06;
/// The rail's centre over the floor of its footprint and out from the wall.
const RAIL_Y: f64 = RAIL_H - 0.012;
const RAIL_Z: f64 = 0.048;

fn rail_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    [params.float("length"), RAIL_H, RAIL_D]
}

/// An S-hook over the rail at `x`: up the back, over, down the front, and a curl at its
/// foot that a tool's ring or hole hangs on. Answers the hook and where the tool hangs.
fn s_hook(x: f64, light: bool) -> (Geometry, [f64; 3]) {
    let wire = 0.0022;
    let r = 0.007 + wire + 0.0005;
    let sides = if light { 4 } else { 6 };
    let over = Geometry::sweep_curve(
        Profile2D::circle(wire, sides),
        Spine3D::arc_3pt(
            [x, RAIL_Y - 0.004, RAIL_Z - r],
            [x, RAIL_Y + r, RAIL_Z],
            [x, RAIL_Y - 0.004, RAIL_Z + r],
            if light { 4 } else { 8 },
        ),
    );
    let drop = RAIL_Y - 0.05;
    let shank = Geometry::sweep(
        section(wire, sides),
        [[x, RAIL_Y - 0.003, RAIL_Z + r], [x, drop, RAIL_Z + r]],
    );
    let curl = Geometry::sweep_curve(
        Profile2D::circle(wire, sides),
        Spine3D::arc_3pt(
            [x, drop + 0.0005, RAIL_Z + r],
            [x, drop - 0.008, RAIL_Z + r - 0.008],
            [x, drop + 0.002, RAIL_Z + r - 0.016],
            if light { 4 } else { 8 },
        ),
    );
    (
        Geometry::union_all([over, shank, curl]),
        [x, drop - 0.008 + wire, RAIL_Z + r - 0.008],
    )
}

/// A tool hanging from `at` (the inside of the hook's curl), by kind: its iron and its wood.
#[allow(clippy::too_many_lines, reason = "four tools in one match")]
fn rail_tool(kind: u64, at: [f64; 3], light: bool) -> (Vec<Geometry>, Vec<Geometry>) {
    let [x, y, z] = at;
    let mut iron = Vec::new();
    let mut wood = Vec::new();
    let sides = if light { 4 } else { 6 };
    // A ring at the top of the handle the hook passes through.
    let ring = Geometry::sweep_closed(
        section(0.002, 4),
        (0..10)
            .map(|k| {
                let t = TAU * f64::from(k) / 10.0;
                [x, y - 0.008 + 0.008 * t.sin(), z + 0.008 * t.cos()]
            })
            .collect::<Vec<_>>(),
    );
    let top = y - 0.016;
    match kind % 4 {
        0 => {
            // A ladle: a hemisphere bowl facing out from the wall, on a long handle.
            let br = 0.033;
            let bowl_y = top - 0.30;
            let n = if light { 12 } else { 16 };
            let mut profile = Vec::new();
            for k in 0..=4 {
                let t = FRAC_PI_2 * f64::from(k) / 4.0;
                profile.push([br * t.sin(), -br * t.cos()]);
            }
            profile.push([br - 0.002, 0.0]);
            for k in (0..4).rev() {
                let t = FRAC_PI_2 * f64::from(k) / 4.0;
                profile.push([(br - 0.002) * t.sin(), -(br - 0.002) * t.cos()]);
            }
            profile.pop();
            profile.push([0.0, -(br - 0.002)]);
            let bowl = turn(profile, n).placed(
                Pose::at([x, bowl_y, z + 0.004]).rotated(DQuat::from_rotation_x(FRAC_PI_2)),
            );
            iron.push(bowl);
            iron.push(Geometry::sweep(
                section(0.0035, sides),
                [[x, top + 0.002, z], [x, bowl_y + br - 0.004, z + 0.002]],
            ));
            iron.push(ring);
        }
        1 => {
            // A skimmer: a disc pierced with seven holes.
            let sr = 0.05;
            let disc_y = top - 0.24;
            let mut disc = drum(sr, 0.0, 0.002, if light { 12 } else { 20 });
            if !light {
                for k in 0..7 {
                    let (hx, hz) = if k == 0 {
                        (0.0, 0.0)
                    } else {
                        let a = TAU * f64::from(k) / 6.0;
                        (sr * 0.55 * a.cos(), sr * 0.55 * a.sin())
                    };
                    disc =
                        disc.subtract(drum(0.006, -0.01, 0.01, 12).placed(Pose::at([hx, 0.0, hz])));
                }
            }
            iron.push(disc.placed(
                Pose::at([x, disc_y, z - 0.004]).rotated(DQuat::from_rotation_x(FRAC_PI_2)),
            ));
            iron.push(Geometry::sweep(
                section(0.0035, sides),
                [[x, top + 0.002, z], [x, disc_y + sr - 0.004, z - 0.002]],
            ));
            iron.push(ring);
        }
        2 => {
            // A wooden spoon, a hole through its handle's end.
            let spoon_y = top - 0.25;
            let mut points = Vec::new();
            for k in 0..10 {
                let t = TAU * f64::from(k) / 10.0;
                points.push([x + 0.026 * t.cos(), spoon_y + 0.034 * t.sin(), z - 0.004]);
                points.push([x + 0.02 * t.cos(), spoon_y + 0.028 * t.sin(), z - 0.012]);
            }
            wood.push(Geometry::hull(points));
            wood.push(Geometry::sweep(
                section(0.006, sides),
                [[x, y - 0.004, z - 0.004], [x, spoon_y + 0.03, z - 0.004]],
            ));
        }
        _ => {
            // A two-tine fork, its tines bent from one bar.
            let fork_y = top - 0.22;
            let spine = Spine3D::filleted(
                [
                    [x - 0.012, fork_y, z],
                    [x - 0.012, fork_y + 0.07, z],
                    [x, fork_y + 0.085, z],
                    [x + 0.012, fork_y + 0.07, z],
                    [x + 0.012, fork_y, z],
                ],
                0.006,
                if light { 2 } else { 3 },
            );
            if let Ok(spine) = spine {
                iron.push(Geometry::sweep_curve(
                    Profile2D::circle(0.0022, sides),
                    spine,
                ));
            }
            iron.push(Geometry::sweep(
                section(0.0035, sides),
                [[x, top + 0.002, z], [x, fork_y + 0.084, z]],
            ));
            iron.push(ring);
        }
    }
    (iron, wood)
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn rail(params: &Params, request: &ThingRequest, size: [f64; 3]) -> Result<Made, ValidationError> {
    let l = size[0];
    let light = merged(params);
    let knob = 0.012;
    let mut iron = vec![Geometry::sweep(
        section(0.007, if light { 6 } else { 8 }),
        [
            [-l * 0.5 + knob, RAIL_Y, RAIL_Z],
            [l * 0.5 - knob, RAIL_Y, RAIL_Z],
        ],
    )];
    for side in [-1.0, 1.0] {
        iron.push(
            Geometry::ball(knob, if light { 4 } else { 6 }).placed(Pose::at([
                side * (l * 0.5 - knob),
                RAIL_Y,
                RAIL_Z,
            ])),
        );
        // A bracket: a plate on the wall and an arm bent out and up to the rail.
        let bx = side * (l * 0.5 - 0.08);
        iron.push(rounded(
            [bx - 0.015, RAIL_Y - 0.085, 0.0],
            [bx + 0.015, RAIL_Y - 0.025, 0.005],
            0.0015,
            1,
        ));
        if let Ok(arm) = Spine3D::filleted(
            [
                [bx, RAIL_Y - 0.05, 0.004],
                [bx, RAIL_Y - 0.05, RAIL_Z],
                [bx, RAIL_Y, RAIL_Z],
            ],
            0.02,
            if light { 2 } else { 4 },
        ) {
            iron.push(Geometry::sweep_curve(
                Profile2D::circle(0.005, if light { 4 } else { 6 }),
                arm,
            ));
        }
        if !light {
            for dy in [-0.075, -0.035] {
                iron.push(shapes::nail(
                    [bx, RAIL_Y + dy, 0.005],
                    [0.0, 0.0, 1.0],
                    0.004,
                ));
            }
        }
    }
    let mut rng = request.stream("utensils");
    let count = 3 + rng.next_u64() % 3;
    let span = l - 0.24;
    let mut wood = Vec::new();
    for k in 0..count {
        #[allow(clippy::cast_precision_loss, reason = "three to five")]
        let t = (k as f64 + 0.5) / count as f64;
        let x = -span * 0.5 + span * t;
        let (hook, at) = s_hook(x, light);
        iron.push(hook);
        let (metal, timber) = rail_tool(rng.next_u64(), at, light);
        iron.extend(metal);
        wood.extend(timber);
    }
    let mut made = Made::default();
    made.fine
        .push(box_el("iron", Geometry::union_all(iron), "cast_iron"));
    if let Some(wood) = super::union(wood) {
        made.fine.push(upright_el("wood", wood, "furniture_inner"));
    }
    made.light.push(box_el(
        "rail-light",
        Geometry::union_all([
            cube(
                [-l * 0.5, RAIL_Y - 0.007, RAIL_Z - 0.007],
                [l * 0.5, RAIL_Y + 0.007, RAIL_Z + 0.007],
            ),
            cube(
                [-span * 0.5 - 0.02, RAIL_Y - 0.33, RAIL_Z - 0.01],
                [span * 0.5 + 0.02, RAIL_Y - 0.02, RAIL_Z],
            ),
        ]),
        "cast_iron",
    ));
    made.coarse.push(box_el(
        "stand-in",
        cube(
            [-l * 0.5, RAIL_Y - 0.3, RAIL_Z - 0.01],
            [l * 0.5, RAIL_Y + 0.007, RAIL_Z + 0.007],
        ),
        "cast_iron",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:butter-churn
// ---------------------------------------------------------------------------------------

/// A churn's staves, height and diameters at its foot and its top.
const CHURN_STAVES: u32 = 14;
const CHURN_H: f64 = 0.75;
const CHURN_FOOT: f64 = 0.34;
const CHURN_TOP: f64 = 0.24;
/// The dasher's shaft over the lid, and its knob.
const DASHER: f64 = 0.45;

fn churn_size(_params: &Params, _request: &ThingRequest) -> [f64; 3] {
    [
        CHURN_FOOT,
        CHURN_H + DASHER + 0.03,
        CHURN_FOOT * reach_of(CHURN_STAVES),
    ]
}

fn churn_radius(y: f64) -> f64 {
    CHURN_FOOT * 0.5 + (CHURN_TOP - CHURN_FOOT) * 0.5 * y / CHURN_H
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn churn(params: &Params, request: &ThingRequest, size: [f64; 3]) -> Result<Made, ValidationError> {
    let light = merged(params);
    let wall = 0.016;
    let rt = CHURN_TOP * 0.5;
    let lid_y = CHURN_H - 0.03;
    let profile = vec![
        [0.0, 0.02],
        [churn_radius(0.02) - wall, 0.02],
        [churn_radius(0.0) - wall + 0.002, 0.0],
        [churn_radius(0.0) - 0.003, 0.0],
        [churn_radius(0.004), 0.004],
        [rt, CHURN_H - 0.003],
        [rt - 0.004, CHURN_H],
        [rt - wall + 0.002, CHURN_H],
        [rt - wall, lid_y - 0.02],
        [churn_radius(0.06) - wall, 0.06],
        [0.0, 0.06],
    ];
    let at = |g: Geometry| moved(g, Pose::at([0.0, 0.0, size[2] * 0.5]));
    let mut made = Made::default();
    made.fine.push(
        turned_el(
            "staves",
            at(shapes::staved(&profile, CHURN_STAVES, !light)),
            "furniture",
        )
        .uv_transform(ashlar::UvTransform::IDENTITY.rotated(90.0))
        .collision(Collision::Hull),
    );
    let outer = vec![
        [0.0, 0.0],
        [churn_radius(0.0), 0.0],
        [rt, CHURN_H],
        [0.0, CHURN_H],
    ];
    let hoops: Vec<Geometry> = [0.1, 0.5, 0.9]
        .iter()
        .map(|share| {
            let y = CHURN_H * share + draw(request, "hoops", -0.004, 0.004);
            if light {
                let r = churn_radius(y);
                turn(
                    vec![
                        [r - 0.004, y - 0.012],
                        [r + 0.0025, y - 0.012],
                        [r + 0.0025, y + 0.012],
                        [r - 0.004, y + 0.012],
                    ],
                    CHURN_STAVES,
                )
            } else {
                shapes::hoop(&outer, y, 0.024, 0.0025, CHURN_STAVES)
            }
        })
        .collect();
    made.fine
        .push(turned_el("hoops", at(Geometry::union_all(hoops)), "iron"));
    // The lid: a turned disc sitting in the mouth, a hole for the dasher.
    let n = if light { 12 } else { 24 };
    let lid = turn(
        vec![
            [0.022, lid_y],
            [rt - wall - 0.001, lid_y],
            [rt - wall - 0.001, CHURN_H],
            [rt - 0.002, CHURN_H],
            [rt - 0.002, CHURN_H + 0.012],
            [rt - 0.012, CHURN_H + 0.02],
            [0.03, CHURN_H + 0.024],
            [0.022, CHURN_H + 0.024],
        ],
        n,
    );
    made.fine.push(turned_el("lid", at(lid), "furniture"));
    let top = CHURN_H + DASHER;
    let dasher = turn(
        vec![
            [0.0, lid_y - 0.2],
            [0.016, lid_y - 0.2],
            [0.016, top - 0.035],
            [0.022, top - 0.03],
            [0.03, top - 0.012],
            [0.026, top + 0.012],
            [0.016, top + 0.026],
            [0.0, top + 0.03],
        ],
        if light { 12 } else { 16 },
    );
    made.fine
        .push(upright_el("dasher", at(dasher), "furniture"));
    made.light.push(
        turned_el(
            "churn-light",
            at(turn(
                vec![
                    [0.0, 0.0],
                    [churn_radius(0.0), 0.0],
                    [rt, CHURN_H],
                    [0.016, CHURN_H],
                    [0.016, top],
                    [0.0, top],
                ],
                12,
            )),
            "furniture",
        )
        .uv_transform(ashlar::UvTransform::IDENTITY.rotated(90.0)),
    );
    made.coarse.push(upright_el(
        "stand-in",
        at(prism(CHURN_FOOT * 0.45, 0.0, CHURN_H, 6)),
        "furniture",
    ));
    Ok(made)
}
