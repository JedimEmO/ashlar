//! Sci-fi storage and growing: lockers, cargo racks, moulded crates and a hydroponic tray.
//!
//! The lockers' doors are hinges and the crate's lid comes off, so the play layer opens one
//! as it opens a cupboard and searches the other as it searches a chest. Every shelf is a
//! surface, so a rack is filled with cases and crates by the same rule that fills a village
//! shelf with crocks.
//!
//! Each family here is registered by [`super::families`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].

#![allow(
    clippy::unnecessary_wraps,
    reason = "every family's build is the one fn pointer the scaffold calls, and some cannot fail"
)]

use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    Axis, Collision, Geometry, Joint, LoftStation, Pose, Profile2D, Socket, SocketSurface,
    ValidationError,
};
use ashlar_things::{Family, ParamRange, ParamSpec, StateSpec, ThingClass};

use super::hearth::{Ask, Built, DETAIL, Made, boxed, ellipse, join, post, round, turned};
use super::{cube, rounded};

/// Every family of this file.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![
        Arc::new(locker()),
        Arc::new(cargo_rack()),
        Arc::new(crate_family()),
        Arc::new(hydro_tray()),
    ]
}

/// Each slot this file's families wear, and the showcase material it is bound to.
pub const SLOTS: &[(&str, &str)] = &[
    ("hydro_water", "showcase:still-water"),
    ("lettuce", "showcase:leaf"),
];

const NO_STATES: &[StateSpec] = &[];
const ONLY_DETAIL: &[ParamSpec] = &[DETAIL];

// ------------------------------------------------------------------ locker

const LOCKER_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "bays",
        range: ParamRange::Int([2, 4]),
        doc: "how many lockers side by side",
    },
    DETAIL,
];

const LOCKER_STATES: &[StateSpec] = &[StateSpec {
    name: "doors",
    values: &["shut", "one-open"],
    default: "shut",
}];

/// One locker bay: across, up and deep.
const BAY: [f64; 3] = [0.4, 1.9, 0.5];
/// How far a door's handle stands proud of it.
const LOCKER_HANDLE: f64 = 0.018;
/// How far a door stands open when one is.
const LOCKER_OPEN: f64 = 1.7;

/// How many bays a request makes.
fn bays(ask: &Ask<'_>) -> u32 {
    u32::try_from(ask.int("bays").clamp(2, 4)).unwrap_or(3)
}

/// The joint a locker's door `k` hangs on.
#[must_use]
pub fn locker_door(k: u32) -> String {
    format!("door-{k}")
}

/// `scifi:locker`: a bank of two to four lockers, each with a vented door on a hinge, a
/// handle and a label, and inside a shelf and a hanging rail. One door may stand open.
fn locker() -> Made {
    Made {
        id: "scifi:locker",
        kind: "locker",
        class: ThingClass::furniture(),
        params: LOCKER_PARAMS,
        states: LOCKER_STATES,
        variants: 3,
        tags: &["container"],
        size: |ask| {
            [
                BAY[0] * f64::from(bays(ask)),
                BAY[1],
                BAY[2] + LOCKER_HANDLE,
            ]
        },
        build: locker_build,
        hook: None,
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "carcass, then each bay's door and fittings"
)]
fn locker_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let count = bays(ask);
    let [bw, h, d] = BAY;
    let w = bw * f64::from(count);
    let x0 = -w * 0.5;
    let seg = if ask.merged { 1 } else { 2 };
    let face = d - 0.022;
    let open = if ask.state("doors") == "one-open" {
        Some(ask.stream("locker-open").next_u64() % u64::from(count))
    } else {
        None
    };
    let mut built = Built::default();
    let cavities = join((0..count).map(|k| {
        let x = x0 + bw * f64::from(k);
        cube([x + 0.02, 0.07, 0.02], [x + bw - 0.02, h - 0.06, d])
    }));
    built.fine.push(
        boxed(
            "carcass",
            rounded([x0, 0.0, 0.0], [-x0, h, face], 0.012, seg).subtract(cavities),
            "steel",
        )
        .cut_material("void")
        .collision(Collision::Bounds),
    );
    let mut inside = Vec::new();
    for k in 0..count {
        let x = x0 + bw * f64::from(k);
        let joint = locker_door(k);
        let hinge = Pose::at([x + 0.014, 0.0, face + 0.01]).rotated(DQuat::from_rotation_z(PI));
        let mut door = rounded(
            [x + 0.014, 0.06, face],
            [x + bw - 0.014, h - 0.05, d],
            0.006,
            seg,
        );
        if !ask.merged {
            door = door.subtract(join((0..6).map(|j| {
                let y = h - 0.36 + 0.034 * f64::from(j);
                rounded(
                    [x + 0.1, y, face - 0.01],
                    [x + bw - 0.1, y + 0.014, d + 0.01],
                    0.003,
                    1,
                )
            })));
        }
        built.fine.push(
            boxed(&format!("door-{k}"), door, "case")
                .cut_material("void")
                .on_joint(&joint),
        );
        let mut fittings = vec![rounded(
            [x + bw - 0.06, 0.9, d - 0.002],
            [x + bw - 0.035, 1.12, d + LOCKER_HANDLE],
            0.005,
            1,
        )];
        if !ask.merged {
            fittings.push(post([x + 0.03, 0.2, d], [x + 0.03, h - 0.2, d], 0.006, 8));
        }
        built
            .fine
            .push(boxed(&format!("handle-{k}"), join(fittings), "anodised").on_joint(&joint));
        built.fine.push(
            boxed(
                &format!("label-{k}"),
                cube(
                    [x + 0.12, h - 0.5, d - 0.001],
                    [x + bw - 0.12, h - 0.44, d + 0.002],
                ),
                "label",
            )
            .on_joint(&joint),
        );
        let mut door_joint = Joint::hinge(joint, hinge, Axis::Y, [0.0, 1.9]);
        if open == Some(u64::from(k)) {
            door_joint = door_joint.starting_at(LOCKER_OPEN);
        }
        built.joints.push(door_joint);
        inside.push(rounded(
            [x + 0.02, 1.52, 0.02],
            [x + bw - 0.02, 1.54, face - 0.02],
            0.004,
            1,
        ));
        inside.push(post(
            [x + 0.02, 1.4, 0.25],
            [x + bw - 0.02, 1.4, 0.25],
            0.01,
            8,
        ));
        built.sockets.push(Socket::surface(
            format!("shelf-{k}"),
            Pose::at([x + bw * 0.5, 1.54, 0.24]),
            SocketSurface::new([bw - 0.08, 0.4]).clear(0.26),
        ));
    }
    built.fine.push(boxed("fittings", join(inside), "anodised"));
    built.middle.push(boxed(
        "locker-light",
        cube([x0, 0.0, 0.0], [-x0, h, d]),
        "steel",
    ));
    built.coarse.push(boxed(
        "locker-far",
        cube([x0, 0.0, 0.0], [-x0, h, d]),
        "steel",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ cargo rack

/// The cargo rack: across, up and deep, and its shelves' heights.
const RACK: [f64; 3] = [1.8, 2.0, 0.6];
const RACK_SHELVES: [f64; 3] = [0.1, 0.75, 1.4];

/// `scifi:cargo-rack`: heavy shelving of four angle uprights, three plate shelves with lips
/// and crossed braces on its back and ends.
fn cargo_rack() -> Made {
    Made {
        id: "scifi:cargo-rack",
        kind: "rack",
        class: ThingClass::furniture(),
        params: ONLY_DETAIL,
        states: NO_STATES,
        variants: 2,
        tags: &["container"],
        size: |_| RACK,
        build: cargo_rack_build,
        hook: None,
    }
}

fn cargo_rack_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let [w, h, d] = RACK;
    let (x0, x1) = (-w * 0.5, w * 0.5);
    let leg = 0.05;
    let mut built = Built::default();
    let mut uprights = Vec::new();
    for (sx, x) in [(1.0, x0), (-1.0, x1)] {
        for (sz, z) in [(1.0, 0.0), (-1.0, d)] {
            let outline = [
                [0.0, 0.0],
                [leg, 0.0],
                [leg, 0.005],
                [0.005, 0.005],
                [0.005, leg],
                [0.0, leg],
            ]
            .map(|[u, v]| [x + sx * u, z + sz * v]);
            uprights.push(Geometry::extrude(outline, h));
        }
    }
    built
        .fine
        .push(boxed("uprights", join(uprights), "anodised").collision(Collision::Bounds));
    let seg = if ask.merged { 1 } else { 2 };
    let mut decks = Vec::new();
    for (k, y) in RACK_SHELVES.into_iter().enumerate() {
        decks.push(rounded(
            [x0 + 0.006, y, 0.006],
            [x1 - 0.006, y + 0.03, d - 0.006],
            0.006,
            seg,
        ));
        if !ask.merged {
            decks.push(rounded(
                [x0 + 0.006, y + 0.03, d - 0.03],
                [x1 - 0.006, y + 0.05, d - 0.008],
                0.003,
                1,
            ));
        }
        built.sockets.push(Socket::surface(
            format!("shelf-{k}"),
            Pose::at([0.0, y + 0.03, d * 0.5 - 0.01]),
            SocketSurface::new([w - 0.1, d - 0.08]).clear(0.55),
        ));
    }
    built.fine.push(boxed("shelves", join(decks), "steel"));
    let n = if ask.merged { 4 } else { 6 };
    let mut braces = Vec::new();
    for pair in RACK_SHELVES.windows(2) {
        let (lo, hi) = (pair[0] + 0.04, pair[1] - 0.01);
        for (a, b) in [(x0 + 0.03, x1 - 0.03), (x1 - 0.03, x0 + 0.03)] {
            braces.push(post([a, lo, 0.012], [b, hi, 0.012], 0.007, n));
        }
        for x in [x0 + 0.012, x1 - 0.012] {
            braces.push(post([x, lo, 0.03], [x, hi, d - 0.03], 0.007, n));
            braces.push(post([x, lo, d - 0.03], [x, hi, 0.03], 0.007, n));
        }
    }
    built.fine.push(round("braces", join(braces), "anodised"));
    let mut light = Vec::new();
    for (x, z) in [
        (x0, 0.0),
        (x1 - leg, 0.0),
        (x0, d - leg),
        (x1 - leg, d - leg),
    ] {
        light.push(cube([x, 0.0, z], [x + leg, h, z + leg]));
    }
    for y in RACK_SHELVES {
        light.push(cube(
            [x0 + 0.002, y, 0.002],
            [x1 - 0.002, y + 0.03, d - 0.002],
        ));
    }
    built.middle.push(boxed("rack-light", join(light), "steel"));
    built.coarse.push(boxed(
        "rack-far",
        join(
            RACK_SHELVES
                .map(|y| cube([x0 + 0.002, y, 0.002], [x1 - 0.002, y + 0.03, d - 0.002]))
                .into_iter()
                .chain([
                    cube([x0, 0.0, 0.0], [x0 + leg, h, d]),
                    cube([x1 - leg, 0.0, 0.0], [x1, h, d]),
                ]),
        ),
        "steel",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ crate

const CRATE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "size",
        range: ParamRange::Float([0.0, 1.0]),
        doc: "from 0.6 by 0.4 by 0.4 to 0.8 by 0.6 by 0.6 metres",
    },
    DETAIL,
];

const CRATE_STATES: &[StateSpec] = &[StateSpec {
    name: "lid",
    values: &["on", "off"],
    default: "on",
}];

/// A crate's size from its request.
fn crate_size(ask: &Ask<'_>) -> [f64; 3] {
    let s = ask.float("size").clamp(0.0, 1.0);
    [0.6 + 0.2 * s, 0.4 + 0.2 * s, 0.4 + 0.2 * s]
}

/// How far a crate's ribs stand out of its walls.
const CRATE_RIB: f64 = 0.012;

/// `scifi:crate`: a moulded crate with ribs round it, rubber corners, a handle pocket in
/// each end, a label and a lid on a seam; with the lid off, its inside is a surface.
fn crate_family() -> Made {
    Made {
        id: "scifi:crate",
        kind: "crate",
        class: ThingClass::furniture(),
        params: CRATE_PARAMS,
        states: CRATE_STATES,
        variants: 4,
        tags: &["container"],
        size: crate_size,
        build: crate_build,
        hook: None,
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "body, ribs, corners, pockets and lid"
)]
fn crate_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let [w, h, d] = crate_size(ask);
    let (x0, x1) = (-w * 0.5, w * 0.5);
    let r = CRATE_RIB;
    let seg = if ask.merged { 1 } else { 2 };
    let lid_on = ask.state("lid") == "on";
    let seam = h - 0.045;
    let mut built = Built::default();
    let mut body = rounded([x0 + r, 0.0, r], [x1 - r, seam, d - r], 0.02, seg);
    let mut cuts = Vec::new();
    for side in [-1.0, 1.0] {
        let x = side * (w * 0.5 - r);
        cuts.push(rounded(
            [x - 0.025, seam - 0.11, d * 0.3],
            [x + 0.025, seam - 0.05, d * 0.7],
            0.012,
            seg,
        ));
    }
    if !lid_on {
        cuts.push(rounded(
            [x0 + r + 0.02, 0.035, r + 0.02],
            [x1 - r - 0.02, h, d - r - 0.02],
            0.015,
            seg,
        ));
    }
    body = body.subtract(join(cuts));
    built.fine.push(
        boxed("body", body, "case")
            .cut_material("void")
            .collision(Collision::Bounds),
    );
    // Ribs round the walls: two upright bands round the front, bottom and back, and a band
    // round the middle.
    let mut ribs = Vec::new();
    for side in [-1.0, 1.0] {
        let x = side * w * 0.27;
        ribs.push(rounded(
            [x - 0.03, 0.0, 0.0],
            [x + 0.03, seam - 0.004, d],
            0.008,
            seg,
        ));
    }
    ribs.push(rounded(
        [x0 + 0.004, 0.07, 0.004],
        [x1 - 0.004, 0.11, d - 0.004],
        0.008,
        seg,
    ));
    built.fine.push(boxed("ribs", join(ribs), "case"));
    let corners = join(
        [
            (x0, 0.0),
            (x1 - 0.07, 0.0),
            (x0, d - 0.07),
            (x1 - 0.07, d - 0.07),
        ]
        .map(|(x, z)| rounded([x, 0.0, z], [x + 0.07, 0.07, z + 0.07], 0.015, seg)),
    );
    built.fine.push(boxed("corners", corners, "rubber"));
    built.fine.push(boxed(
        "label",
        cube(
            [-w * 0.14, seam - 0.16, d - r - 0.001],
            [w * 0.14, seam - 0.06, d - r + 0.003],
        ),
        "label",
    ));
    built.fine.push(boxed(
        "status",
        cube(
            [w * 0.17, seam - 0.08, d - r - 0.001],
            [w * 0.17 + 0.03, seam - 0.07, d - r + 0.004],
        ),
        "status_green",
    ));
    if lid_on {
        built.fine.push(boxed(
            "lid",
            join([
                rounded([x0 + r, seam, r], [x1 - r, h, d - r], 0.018, seg),
                rounded(
                    [x0 + 0.004, seam + 0.004, 0.004],
                    [x1 - 0.004, seam + 0.022, d - 0.004],
                    0.008,
                    seg,
                ),
            ]),
            "case",
        ));
        built.sockets.push(Socket::surface(
            "top",
            Pose::at([0.0, h, d * 0.5]),
            SocketSurface::new([w - 0.08, d - 0.08]).clear(1.0),
        ));
    } else {
        built.sockets.push(Socket::surface(
            "inside",
            Pose::at([0.0, 0.035, d * 0.5]),
            SocketSurface::new([w - 2.0 * r - 0.06, d - 2.0 * r - 0.06]).clear(h - 0.06),
        ));
    }
    built.middle.push(boxed(
        "crate-light",
        cube([x0, 0.0, 0.0], [x1, if lid_on { h } else { seam }, d]),
        "case",
    ));
    built.coarse.push(boxed(
        "crate-far",
        cube([x0, 0.0, 0.0], [x1, seam, d]),
        "case",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ hydroponic tray

/// The tray: across, its rim's height and deep, and where its grow light hangs.
const TRAY: [f64; 3] = [1.2, 0.95, 0.4];
const GROW_LIGHT: f64 = 1.45;

/// `scifi:hydro-tray`: a trough on a steel stand, a foam raft on water holding two rows of
/// six lettuces, a channel of open water at its front and a grow light on two posts over it.
fn hydro_tray() -> Made {
    Made {
        id: "scifi:hydro-tray",
        kind: "hydro-tray",
        class: ThingClass::furniture(),
        params: ONLY_DETAIL,
        states: NO_STATES,
        variants: 2,
        tags: &["food"],
        size: |_| [TRAY[0], GROW_LIGHT + 0.05, TRAY[2]],
        build: hydro_build,
        hook: None,
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "stand, trough, raft, lettuces and light"
)]
fn hydro_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let [w, top, d] = TRAY;
    let (x0, x1) = (-w * 0.5, w * 0.5);
    let seg = if ask.merged { 1 } else { 2 };
    let floor = top - 0.15;
    let mut built = Built::default();
    // The stand: four legs, rails low and under the trough.
    let bar = |min: [f64; 3], max: [f64; 3], r: f64| {
        if ask.merged {
            cube(min, max)
        } else {
            rounded(min, max, r, 1)
        }
    };
    let mut stand = Vec::new();
    for x in [x0 + 0.04, x1 - 0.08] {
        for z in [0.03, d - 0.07] {
            stand.push(bar([x, 0.0, z], [x + 0.04, floor, z + 0.04], 0.006));
        }
    }
    for y in [0.14, floor - 0.05] {
        stand.push(bar(
            [x0 + 0.06, y, 0.035],
            [x1 - 0.06, y + 0.035, 0.065],
            0.004,
        ));
        stand.push(bar(
            [x0 + 0.06, y, d - 0.065],
            [x1 - 0.06, y + 0.035, d - 0.035],
            0.004,
        ));
    }
    built.fine.push(boxed("stand", join(stand), "anodised"));
    let trough = rounded([x0, floor, 0.0], [x1, top, d], 0.012, seg).subtract(cube(
        [x0 + 0.02, floor + 0.03, 0.02],
        [x1 - 0.02, top + 0.01, d - 0.02],
    ));
    built
        .fine
        .push(boxed("trough", trough, "case").collision(Collision::Bounds));
    let water = top - 0.035;
    built.fine.push(boxed(
        "water",
        cube(
            [x0 + 0.018, floor + 0.028, 0.018],
            [x1 - 0.018, water, d - 0.018],
        ),
        "hydro_water",
    ));
    // The raft over the back of the water, a hole for each plant; the front is open channel.
    let raft_z = [0.021, d - 0.085];
    let rows = [0.1, 0.235];
    let columns: Vec<f64> = (0..6).map(|k| x0 + 0.1 + 0.2 * f64::from(k)).collect();
    let mut raft = cube(
        [x0 + 0.021, water - 0.004, raft_z[0]],
        [x1 - 0.021, water + 0.018, raft_z[1]],
    );
    if !ask.merged {
        raft = raft.subtract(join(columns.iter().flat_map(|x| {
            rows.map(|z| {
                Geometry::cylinder(0.035, 0.05, 12).placed(Pose::at([*x, water - 0.01, z]))
            })
        })));
    }
    built
        .fine
        .push(boxed("raft", raft, "foam").cut_material("void"));
    // Lettuces: a turned heart and four outer leaves curling out from it.
    let mut rng = ask.stream("lettuces");
    let mut hearts = Vec::new();
    let mut leaves = Vec::new();
    let n = ask.segs(14);
    let leaf_points = if ask.merged { 4 } else { 8 };
    let base = water + 0.012;
    for x in &columns {
        for z in rows {
            let s = rng.range(1.15, 1.35);
            hearts.push(turned(
                vec![
                    [0.0, 0.0],
                    [0.03 * s, 0.002],
                    [0.048 * s, 0.022 * s],
                    [0.05 * s, 0.04 * s],
                    [0.038 * s, 0.062 * s],
                    [0.018 * s, 0.074 * s],
                    [0.0, 0.078 * s],
                ],
                n,
                [*x, base, z],
            ));
            let turn = rng.range(0.0, TAU);
            for k in 0..4 {
                let a = turn + TAU * f64::from(k) / 4.0 + rng.range(-0.2, 0.2);
                let out = DVec3::new(a.cos(), 0.0, a.sin());
                let rise = rng.range(0.5, 0.8);
                let stations = [
                    (0.0, 0.02, 0.003),
                    (0.045, 0.046, 0.004),
                    (0.075, 0.04, 0.003),
                    (0.09, 0.012, 0.002),
                ];
                let centre = DVec3::new(*x, base + 0.004, z);
                leaves.push(Geometry::loft(stations.iter().enumerate().map(
                    |(j, (along, wide, thick))| {
                        #[allow(clippy::cast_precision_loss, reason = "four stations")]
                        let curl = rise * (1.0 - 0.45 * j as f64);
                        let dir = (out * curl.cos() + DVec3::Y * curl.sin()).normalize();
                        let at = centre + out * (along * 0.9) + DVec3::Y * (along * rise * 0.8);
                        LoftStation::frame(
                            at.to_array(),
                            dir.to_array(),
                            DVec3::Y.cross(out).cross(dir).to_array(),
                            Profile2D::polygon(
                                ellipse([0.0, 0.0], [*wide * 0.5, *thick], 0.0, leaf_points)
                                    .into_iter()
                                    .map(|p| [p[0], p[2]]),
                            ),
                        )
                    },
                )));
            }
        }
    }
    built.fine.push(round("hearts", join(hearts), "lettuce"));
    built.fine.push(boxed("leaves", join(leaves), "lettuce"));
    // The grow light on two posts from the trough's back.
    let mut lamp = vec![rounded(
        [x0 + 0.05, GROW_LIGHT, 0.12],
        [x1 - 0.05, GROW_LIGHT + 0.05, 0.28],
        0.01,
        seg,
    )];
    for x in [x0 + 0.08, x1 - 0.12] {
        lamp.push(rounded(
            [x, top - 0.02, 0.0],
            [x + 0.04, GROW_LIGHT + 0.05, 0.035],
            0.006,
            1,
        ));
        lamp.push(rounded(
            [x, GROW_LIGHT + 0.01, 0.0],
            [x + 0.04, GROW_LIGHT + 0.04, 0.14],
            0.006,
            1,
        ));
    }
    built.fine.push(boxed("lamp", join(lamp), "case"));
    built.fine.push(boxed(
        "grow-light",
        cube(
            [x0 + 0.08, GROW_LIGHT - 0.004, 0.14],
            [x1 - 0.08, GROW_LIGHT + 0.002, 0.26],
        ),
        "glow",
    ));
    built.middle.push(boxed(
        "tray-light",
        join([
            cube([x0, floor, 0.0], [x1, top, d]),
            cube([x0 + 0.04, 0.0, 0.03], [x1 - 0.04, floor, d - 0.03]),
            cube(
                [x0 + 0.05, GROW_LIGHT, 0.12],
                [x1 - 0.05, GROW_LIGHT + 0.05, 0.28],
            ),
            cube([x0 + 0.08, top, 0.0], [x0 + 0.12, GROW_LIGHT, 0.035]),
            cube([x1 - 0.12, top, 0.0], [x1 - 0.08, GROW_LIGHT, 0.035]),
        ]),
        "case",
    ));
    built.middle.push(boxed(
        "plants-light",
        join(columns.iter().flat_map(|x| {
            rows.map(|z| cube([x - 0.05, top, z - 0.05], [x + 0.05, top + 0.06, z + 0.05]))
        })),
        "lettuce",
    ));
    built.coarse.push(boxed(
        "tray-far",
        join([
            cube([x0, 0.0, 0.0], [x1, top, d]),
            cube(
                [x0 + 0.05, GROW_LIGHT, 0.12],
                [x1 - 0.05, GROW_LIGHT + 0.05, 0.28],
            ),
        ]),
        "case",
    ));
    Ok(built)
}
