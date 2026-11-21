//! Sci-fi devices: terminals, consoles, the generator, wall panels, floor lights and the
//! railing.
//!
//! These furnish the kit's interiors where its first pieces were plates. A terminal's screen
//! is one cell of the screen atlas, so eight terminals on a wall show eight different
//! screens. The generator's rotor is a joint, the one moving part of the set. The railing is
//! a [`RunStyle`], laid along a deck edge by the run machinery as the fences are.
//!
//! Each family here is registered by [`super::families`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].

#![allow(
    clippy::unnecessary_wraps,
    reason = "every family's build is the one fn pointer the scaffold calls, and some cannot fail"
)]

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::{
    Axis, Collision, Element, Geometry, Joint, Pose, Profile2D, Socket, SocketSurface, Spine3D,
    StandIn, UvTransform, ValidationError,
};
use ashlar_things::{
    Bay, Family, Gate, GateKind, ParamRange, ParamSpec, RunStyle, SplitMix64, StateSpec, Station,
    ThingClass, ThingRequest,
};

use super::hearth::{
    Ask, Built, DETAIL, Made, bent, boxed, join, moved, post, round, swept, torus, turned,
};
use super::{cube, rounded};

/// Every family of this file.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![
        Arc::new(terminal()),
        Arc::new(console()),
        Arc::new(generator()),
        Arc::new(wall_panel()),
        Arc::new(floor_light()),
    ]
}

/// Every run style of this file.
#[must_use]
pub fn styles() -> Vec<Arc<dyn RunStyle>> {
    vec![Arc::new(Railing)]
}

/// Each slot this file's families wear, and the showcase material it is bound to.
pub const SLOTS: &[(&str, &str)] = &[
    ("screen_atlas", "showcase:screen-cyan"),
    ("screen_off", "showcase:screen-off"),
    ("conduit", "showcase:conduit"),
    ("glow", "showcase:core-glow"),
    ("void", "library:dark-recess"),
];

/// The screen atlas's cells, four across and two down.
const SCREEN_CELLS: u32 = 8;

const NO_STATES: &[StateSpec] = &[];
const ONLY_DETAIL: &[ParamSpec] = &[DETAIL];

/// The UVs that map a face from `min` to `max` (`[x, y]`, part metres, read by the box
/// mapping) into `cell` of the screen atlas.
fn screen_map(cell: u32, min: [f64; 2], max: [f64; 2]) -> UvTransform {
    let (column, row) = (f64::from(cell % 4), f64::from((cell / 4) % 2));
    let scale = [0.25 / (max[0] - min[0]), 0.5 / (max[1] - min[1])];
    UvTransform::IDENTITY.scaled(scale).shifted([
        column * 0.25 - min[0] * scale[0],
        row * 0.5 - min[1] * scale[1],
    ])
}

/// The cell a request's screen shows.
fn screen_cell(ask: &Ask<'_>) -> u32 {
    u32::try_from(ask.stream("screen-cell").next_u64() % u64::from(SCREEN_CELLS)).unwrap_or(0)
}

// ------------------------------------------------------------------ terminal

/// A terminal's housing, `[across, up, deep]`.
const MONITOR: [f64; 3] = [0.46, 0.34, 0.08];
/// How far back a desk terminal's screen leans.
const MONITOR_LEAN: f64 = 0.26;

const TERMINAL_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "mount",
        range: ParamRange::Choice(&["wall", "desk"]),
        doc: "hung flat on a wall, or standing on a desk with a keyboard deck",
    },
    DETAIL,
];

const TERMINAL_STATES: &[StateSpec] = &[StateSpec {
    name: "screen",
    values: &["on", "off"],
    default: "on",
}];

/// A terminal's monitor in its own frame, back on z = 0, face to +Z, base on y = 0: a
/// rounded housing with the screen set 3 mm into it, a bezel round it, a status light and
/// three buttons under it.
pub(crate) fn monitor(cell: u32, on: bool, merged: bool, prefix: &str) -> Vec<Element> {
    let [w, h, d] = MONITOR;
    let (sx, sy) = (0.2, [0.05, 0.31]);
    let housing = rounded(
        [-w * 0.5, 0.0, 0.0],
        [w * 0.5, h, d],
        0.012,
        if merged { 1 } else { 2 },
    )
    .subtract(cube(
        [-sx - 0.002, sy[0] - 0.002, d - 0.006],
        [sx + 0.002, sy[1] + 0.002, d + 0.01],
    ));
    let screen = cube([-sx, sy[0], d - 0.007], [sx, sy[1], d - 0.003]);
    let bezel = cube(
        [-sx - 0.012, sy[0] - 0.012, d - 0.004],
        [sx + 0.012, sy[1] + 0.012, d + 0.004],
    )
    .subtract(cube(
        [-sx - 0.002, sy[0] - 0.002, d - 0.01],
        [sx + 0.002, sy[1] + 0.002, d + 0.01],
    ));
    let name = |id: &str| format!("{prefix}{id}");
    let mut out = vec![
        boxed(&name("housing"), housing, "case").cut_material("void"),
        boxed(
            &name("screen"),
            screen,
            if on { "screen_atlas" } else { "screen_off" },
        )
        .uv_transform(screen_map(cell, [-sx, sy[0]], [sx, sy[1]])),
        boxed(&name("bezel"), bezel, "anodised"),
        boxed(
            &name("status"),
            cube([0.17, 0.018, d - 0.001], [0.186, 0.026, d + 0.003]),
            if on { "status_green" } else { "status_red" },
        ),
    ];
    if !merged {
        out.push(boxed(
            &name("buttons"),
            join((0..3).map(|k| {
                let x = -0.17 + 0.03 * f64::from(k);
                rounded([x, 0.014, d - 0.002], [x + 0.02, 0.03, d + 0.004], 0.002, 1)
            })),
            "anodised",
        ));
    }
    out
}

/// Where a desk terminal's monitor stands, and how far the whole thing reaches up and out.
fn desk_frame() -> (Pose, f64, f64) {
    let [_, h, d] = MONITOR;
    let lean = DQuat::from_rotation_x(-MONITOR_LEAN);
    let corners = [[0.0, 0.0], [h, 0.0], [0.0, d + 0.004], [h, d + 0.004]];
    let turned: Vec<DVec3> = corners
        .iter()
        .map(|[y, z]| lean * DVec3::new(0.0, *y, *z))
        .collect();
    let min_z = turned.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
    let max_z = turned.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
    let top = turned.iter().map(|p| p.y).fold(0.0, f64::max);
    let lift = 0.06;
    (
        Pose::at([0.0, lift, -min_z]).rotated(lean),
        lift + top,
        max_z - min_z,
    )
}

/// A desk terminal's keyboard deck: from where it starts behind, to its front.
const DECK: [f64; 2] = [0.03, 0.2];

/// `scifi:terminal`: a monitor on a wall, or on a desk with a stand and a sloped keyboard
/// deck of forty keys; its screen one cell of the screen atlas, or dark.
fn terminal() -> Made {
    Made {
        id: "scifi:terminal",
        kind: "terminal",
        class: ThingClass::furniture(),
        params: TERMINAL_PARAMS,
        states: TERMINAL_STATES,
        variants: SCREEN_CELLS,
        tags: &["readable"],
        size: |ask| {
            if ask.choice("mount") == "desk" {
                let (_, top, deep) = desk_frame();
                [MONITOR[0], top, deep + DECK[0] + DECK[1]]
            } else {
                [MONITOR[0], MONITOR[1], MONITOR[2] + 0.004]
            }
        },
        build: terminal_build,
        hook: None,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn terminal_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let on = ask.state("screen") == "on";
    let cell = screen_cell(ask);
    let desk = ask.choice("mount") == "desk";
    let mut built = Built::default();
    let [w, h, d] = MONITOR;
    let (pose, _, deep) = if desk {
        desk_frame()
    } else {
        (Pose::default(), h, d)
    };
    for element in monitor(cell, on, ask.merged, "") {
        let geometry = moved(element.geometry.clone(), pose);
        built.fine.push(Element {
            geometry,
            ..element
        });
    }
    if desk {
        // The stand: a foot under the monitor and a neck up its back.
        let foot = rounded([-0.12, 0.0, 0.01], [0.12, 0.014, deep - 0.01], 0.006, 1);
        let back = |y: f64, z: f64| pose.transform_point(DVec3::new(0.0, y, z));
        let mut neck = Vec::new();
        for x in [-0.04, 0.04] {
            for (y, z) in [(0.08, 0.012), (0.2, 0.012)] {
                let p = back(y, z);
                neck.push([x, p.y, p.z]);
            }
            neck.push([x, 0.012, 0.03]);
            neck.push([x, 0.012, 0.09]);
        }
        built.fine.push(boxed(
            "stand",
            join([foot, Geometry::hull(neck)]),
            "anodised",
        ));
        // The deck slopes up from its front to the monitor's foot.
        let (z0, z1) = (deep + DECK[0], deep + DECK[0] + DECK[1]);
        let (low, high) = (0.014, 0.04);
        let wedge = Geometry::hull(
            [-w * 0.5, w * 0.5]
                .into_iter()
                .flat_map(|x| [[x, 0.0, z0], [x, high, z0], [x, low, z1], [x, 0.0, z1]]),
        );
        built
            .fine
            .push(boxed("deck", wedge, "case").collision(Collision::Bounds));
        let slope = (high - low).atan2(z1 - z0);
        let on_deck = |x: f64, t: f64| {
            let z = z0 + (z1 - z0) * t;
            let y = high + (low - high) * t;
            Pose::at([x, y, z]).rotated(DQuat::from_rotation_x(slope))
        };
        let mut keys = Vec::new();
        for row in 0..4 {
            for column in 0..10 {
                let x = -0.205 + 0.018 * f64::from(column);
                let t = 0.18 + 0.19 * f64::from(row);
                let key = if ask.merged {
                    Geometry::cuboid([0.014, 0.004, 0.014])
                } else {
                    Geometry::rounded_box([0.014, 0.004, 0.014], 0.002, 1)
                };
                keys.push(moved(
                    key,
                    on_deck(x, t).compose(Pose::at([0.0, -0.001, -0.007])),
                ));
            }
        }
        built.fine.push(boxed("keys", join(keys), "anodised"));
        built.fine.push(boxed(
            "pad",
            moved(
                cube([0.0, -0.001, -0.05], [0.16, 0.002, 0.05]),
                on_deck(0.02, 0.5),
            ),
            "void",
        ));
        built.middle.push(boxed(
            "deck-light",
            Geometry::hull(
                [-w * 0.5, w * 0.5]
                    .into_iter()
                    .flat_map(|x| [[x, 0.0, z0], [x, high, z0], [x, low, z1], [x, 0.0, z1]]),
            ),
            "case",
        ));
    }
    built.middle.push(boxed(
        "housing-light",
        moved(cube([-w * 0.5, 0.0, 0.0], [w * 0.5, h, d]), pose),
        "case",
    ));
    built.middle.push(
        boxed(
            "screen-light",
            moved(cube([-0.2, 0.05, d], [0.2, 0.31, d + 0.003]), pose),
            if on { "screen_atlas" } else { "screen_off" },
        )
        .uv_transform(screen_map(cell, [-0.2, 0.05], [0.2, 0.31])),
    );
    built.coarse.push(boxed(
        "terminal-far",
        moved(cube([-w * 0.5, 0.0, 0.0], [w * 0.5, h, d]), pose),
        "case",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ console

const CONSOLE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([1.2, 1.6]),
        doc: "across the desk, metres",
    },
    DETAIL,
];

/// The console's desk: its height and its depth.
const DESK: [f64; 2] = [0.785, 0.62];
/// How far the carcass stands off the wall, for the conduit behind it.
const CONSOLE_BACK: f64 = 0.07;

/// `scifi:console`: a carcass on a plinth with louvred sides, a desk carrying two terminal
/// screens on a riser and a keyboard, a conduit down its back to the floor. The desk's front
/// is a `top` a slate or a mug stands on.
fn console() -> Made {
    Made {
        id: "scifi:console",
        kind: "console",
        class: ThingClass::furniture(),
        params: CONSOLE_PARAMS,
        states: NO_STATES,
        variants: 3,
        tags: &[],
        size: |ask| {
            let lean = DQuat::from_rotation_x(-0.2);
            let top = (lean * DVec3::new(0.0, MONITOR[1], MONITOR[2] + 0.004)).y;
            [
                ask.float("width").clamp(1.2, 1.6),
                DESK[0] + 0.07 + top + 0.01,
                DESK[1],
            ]
        },
        build: console_build,
        hook: None,
    }
}

#[allow(clippy::too_many_lines, reason = "carcass, desk, screens and conduit")]
fn console_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let w = ask.float("width").clamp(1.2, 1.6);
    let (x0, x1) = (-w * 0.5, w * 0.5);
    let [desk_y, deep] = DESK;
    let seg = if ask.merged { 1 } else { 2 };
    let mut built = Built::default();
    // The carcass with six louvres cut in each side.
    let mut carcass = rounded(
        [x0 + 0.02, 0.07, CONSOLE_BACK],
        [x1 - 0.02, desk_y - 0.04, 0.52],
        0.02,
        seg,
    );
    let mut louvres = Vec::new();
    for side in [x0 + 0.02, x1 - 0.02] {
        for k in 0..6 {
            let y = 0.24 + 0.065 * f64::from(k);
            louvres.push(cube(
                [side - 0.012, y, 0.16],
                [side + 0.012, y + 0.022, 0.43],
            ));
        }
    }
    // An access panel let into the front.
    louvres.push(cube([x0 + 0.12, 0.16, 0.515], [x1 - 0.12, 0.6, 0.53]));
    carcass = carcass.subtract(join(louvres));
    let desk = rounded([x0, desk_y - 0.045, 0.05], [x1, desk_y, deep], 0.012, seg);
    built.fine.push(
        boxed("carcass", join([carcass, desk]), "case")
            .cut_material("void")
            .collision(Collision::Bounds),
    );
    built.fine.push(boxed(
        "plinth",
        rounded(
            [x0 + 0.06, 0.0, CONSOLE_BACK + 0.03],
            [x1 - 0.06, 0.075, 0.48],
            0.008,
            1,
        ),
        "rubber",
    ));
    built.fine.push(boxed(
        "fittings",
        join([
            // The access panel sits in its recess with a dark gap round it.
            rounded(
                [x0 + 0.126, 0.166, 0.512],
                [x1 - 0.126, 0.594, 0.5185],
                0.004,
                1,
            ),
            rounded([-0.08, 0.5, 0.517], [0.08, 0.53, 0.54], 0.006, 1),
            rounded(
                [x0 + 0.05, desk_y, 0.05],
                [x1 - 0.05, desk_y + 0.07, 0.17],
                0.01,
                seg,
            ),
        ]),
        "anodised",
    ));
    // Two screens on the riser, leaning back a little.
    let lean = DQuat::from_rotation_x(-0.2);
    let mut rng = ask.stream("console");
    let first = u32::try_from(rng.next_u64() % u64::from(SCREEN_CELLS)).unwrap_or(0);
    for (k, x) in [x0 * 0.5, x1 * 0.5].into_iter().enumerate() {
        let cell = (first + 3 * u32::try_from(k).unwrap_or(0)) % SCREEN_CELLS;
        let pose = Pose::at([x, desk_y + 0.07, 0.07]).rotated(lean);
        for element in monitor(cell, true, ask.merged, &format!("screen-{k}-")) {
            let geometry = moved(element.geometry.clone(), pose);
            built.fine.push(Element {
                geometry,
                ..element
            });
        }
    }
    // A keyboard of plain keys in a low frame behind the free strip of desk.
    let keys = Geometry::cuboid([0.016, 0.006, 0.016])
        .placed(Pose::at([-0.27, desk_y + 0.008, 0.22]))
        .arrayed(16, Pose::at([0.034, 0.0, 0.0]))
        .arrayed(3, Pose::at([0.0, 0.0, 0.03]));
    built.fine.push(boxed(
        "keyboard",
        rounded(
            [-0.3, desk_y - 0.002, 0.2],
            [0.3, desk_y + 0.01, 0.32],
            0.004,
            1,
        ),
        "rubber",
    ));
    if !ask.merged {
        built.fine.push(boxed("keys", keys, "anodised"));
    }
    built.fine.push(boxed(
        "strip",
        cube(
            [x0 + 0.04, desk_y - 0.03, deep - 0.002],
            [x1 - 0.04, desk_y - 0.018, deep + 0.0005],
        ),
        "glow",
    ));
    // The conduit: out of the riser's back, down behind the carcass, into a box on the floor.
    let x = x1 - 0.16;
    let conduit = bent(
        &[
            [x, desk_y + 0.035, 0.15],
            [x, desk_y + 0.035, 0.024],
            [x, 0.12, 0.024],
            [x - 0.14, 0.12, 0.024],
            [x - 0.14, 0.0, 0.024],
        ],
        0.05,
        0.022,
        ask.segs(12),
    )?;
    built.fine.push(swept("conduit", conduit, "conduit"));
    built.fine.push(boxed(
        "junction",
        rounded(
            [x - 0.2, 0.0, 0.0],
            [x - 0.08, 0.06, CONSOLE_BACK],
            0.008,
            1,
        ),
        "steel",
    ));
    built.sockets.push(Socket::surface(
        "top",
        Pose::at([0.0, desk_y, 0.47]),
        SocketSurface::new([w - 0.14, 0.26]).clear(0.4),
    ));

    built.middle.push(boxed(
        "console-light",
        join([
            cube(
                [x0 + 0.02, 0.0, CONSOLE_BACK],
                [x1 - 0.02, desk_y - 0.04, 0.52],
            ),
            cube([x0, desk_y - 0.045, 0.05], [x1, desk_y, deep]),
            cube([x0 + 0.05, desk_y, 0.05], [x1 - 0.05, desk_y + 0.07, 0.17]),
        ]),
        "case",
    ));
    for (k, x) in [x0 * 0.5, x1 * 0.5].into_iter().enumerate() {
        let pose = Pose::at([x, desk_y + 0.07, 0.07]).rotated(lean);
        built.middle.push(boxed(
            &format!("screen-{k}-light"),
            moved(
                cube([-0.23, 0.0, 0.0], [0.23, MONITOR[1], MONITOR[2]]),
                pose,
            ),
            "case",
        ));
    }
    built.coarse.push(boxed(
        "console-far",
        join([
            cube([x0, 0.0, CONSOLE_BACK], [x1, desk_y, deep]),
            cube([x0 + 0.05, desk_y, 0.02], [x1 - 0.05, desk_y + 0.37, 0.15]),
        ]),
        "case",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ generator

/// The generator's housing radius and height.
const GENERATOR: [f64; 2] = [0.56, 1.8];
/// How far its pipes reach out to either side of its axis.
const GENERATOR_PIPES: f64 = 0.68;

/// `scifi:generator`: a turned housing ribbed below and finned above, a caged band between
/// with a glowing core ring and a rotor spinning behind the bars, and two pipes off its base
/// down into the floor.
fn generator() -> Made {
    Made {
        id: "scifi:generator",
        kind: "generator",
        class: ThingClass::furniture(),
        params: ONLY_DETAIL,
        states: NO_STATES,
        variants: 2,
        tags: &[],
        size: |_| [2.0 * GENERATOR_PIPES, GENERATOR[1], 2.0 * GENERATOR[0]],
        build: generator_build,
        hook: None,
    }
}

/// The joint the generator's rotor spins on.
pub const ROTOR: &str = "rotor";

#[allow(
    clippy::too_many_lines,
    reason = "housing, cage, rotor, fins and pipes"
)]
fn generator_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let [r, h] = GENERATOR;
    let cz = r;
    let n = ask.segs(48);
    let at = [0.0, 0.0, cz];
    let rib = |y: f64| {
        [
            [0.5, y - 0.012],
            [0.52, y],
            [0.52, y + 0.03],
            [0.5, y + 0.042],
        ]
    };
    let mut lower = vec![[0.0, 0.0], [r, 0.0], [r, 0.05], [0.5, 0.075]];
    lower.extend(rib(0.2));
    lower.extend(rib(0.45));
    lower.extend([[0.5, 0.66], [0.53, 0.68], [0.53, 0.72], [0.0, 0.72]]);
    let upper = vec![
        [0.0, 1.18],
        [0.53, 1.18],
        [0.53, 1.22],
        [0.5, 1.245],
        [0.5, 1.52],
        [0.48, 1.6],
        [0.42, 1.7],
        [0.3, 1.77],
        [0.12, 1.8],
        [0.0, h],
    ];
    let mut built = Built::default();
    built.fine.push(
        round(
            "housing",
            join([turned(lower, n, at), turned(upper, n, at)]),
            "steel",
        )
        .collision(Collision::Hull),
    );
    let bars = if ask.merged { 8 } else { 16 };
    built.fine.push(round(
        "cage",
        join((0..bars).map(|k| {
            let a = TAU * f64::from(k) / f64::from(bars);
            let (x, z) = (0.505 * a.cos(), cz + 0.505 * a.sin());
            post([x, 0.715, z], [x, 1.185, z], 0.012, 6)
        })),
        "anodised",
    ));
    built.fine.push(round(
        "core",
        join([
            turned(
                vec![[0.4, 0.72], [0.5, 0.72], [0.5, 0.745], [0.4, 0.745]],
                n,
                at,
            ),
            turned(
                vec![[0.4, 1.155], [0.5, 1.155], [0.5, 1.18], [0.4, 1.18]],
                n,
                at,
            ),
            Geometry::cylinder(0.07, 0.43, ask.segs(16)).placed(Pose::at([0.0, 0.735, cz])),
        ]),
        "glow",
    ));
    let fins = if ask.merged { 12 } else { 24 };
    let fin = if ask.merged {
        Geometry::cuboid([0.07, 0.28, 0.012])
    } else {
        Geometry::rounded_box([0.07, 0.28, 0.012], 0.004, 1)
    };
    built.fine.push(boxed(
        "fins",
        fin.placed(Pose::at([0.49, 1.26, -0.006]))
            .arrayed(
                fins,
                Pose::default().rotated(DQuat::from_rotation_y(TAU / f64::from(fins))),
            )
            .placed(Pose::at(at)),
        "steel",
    ));
    // The rotor: a hub and four swept vanes, inside the cage on its joint.
    let mut vanes =
        vec![Geometry::cylinder(0.09, 0.4, ask.segs(16)).placed(Pose::at([0.0, 0.75, cz]))];
    for k in 0..4 {
        let a = FRAC_PI_2 * f64::from(k);
        let vane = rounded([0.085, 0.77, -0.008], [0.4, 1.13, 0.008], 0.004, 1);
        vanes.push(moved(
            vane,
            Pose::at(at).rotated(DQuat::from_rotation_y(a + 0.15)),
        ));
    }
    built
        .fine
        .push(boxed("rotor", join(vanes), "anodised").on_joint(ROTOR));
    built
        .joints
        .push(Joint::rotor(ROTOR, Pose::at(at), Axis::Y, 1.2));
    // Two pipes off the base, each down into a flange on the floor.
    let mut pipes = Vec::new();
    for side in [-1.0, 1.0] {
        let x = side * (GENERATOR_PIPES - 0.06);
        pipes.push(bent(
            &[[side * 0.4, 0.36, cz], [x, 0.36, cz], [x, 0.03, cz]],
            0.09,
            0.04,
            ask.segs(14),
        )?);
        pipes.push(turned(
            vec![
                [0.0, 0.0],
                [0.06, 0.0],
                [0.06, 0.03],
                [0.046, 0.045],
                [0.0, 0.045],
            ],
            ask.segs(16),
            [x, 0.0, cz],
        ));
        pipes.push(
            turned(
                vec![[0.0, -0.03], [0.055, -0.03], [0.055, 0.03], [0.0, 0.03]],
                ask.segs(16),
                [0.0, 0.0, 0.0],
            )
            .placed(Pose::at([side * 0.5, 0.36, cz]).rotated(DQuat::from_rotation_z(FRAC_PI_2))),
        );
    }
    built.fine.push(swept("pipes", join(pipes), "conduit"));
    built.middle.push(round(
        "housing-light",
        turned(
            vec![
                [0.0, 0.0],
                [r, 0.0],
                [r, 0.06],
                [0.5, 0.08],
                [0.5, 1.52],
                [0.42, 1.7],
                [0.0, h],
            ],
            16,
            at,
        ),
        "steel",
    ));
    built.middle.push(round(
        "core-light",
        turned(
            vec![[0.5, 0.72], [0.505, 0.72], [0.505, 1.18], [0.5, 1.18]],
            16,
            at,
        ),
        "glow",
    ));
    built.middle.push(boxed(
        "pipes-light",
        join([-1.0, 1.0].map(|side: f64| {
            let x = side * (GENERATOR_PIPES - 0.06);
            join([
                post([side * 0.45, 0.36, cz], [x, 0.36, cz], 0.04, 6),
                post([x, 0.0, cz], [x, 0.36, cz], 0.045, 6),
            ])
        })),
        "conduit",
    ));
    built.coarse.push(round(
        "generator-far",
        Geometry::cylinder(0.52, h - 0.05, 8).placed(Pose::at(at)),
        "steel",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ wall panel

const PANEL_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.9, 1.4]),
        doc: "across the back plate, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([1.2, 1.8]),
        doc: "up the back plate, metres",
    },
    ParamSpec {
        name: "conduits",
        range: ParamRange::Int([3, 5]),
        doc: "how many conduits run up it, as many as its width has room for",
    },
    DETAIL,
];

const PANEL_STATES: &[StateSpec] = &[StateSpec {
    name: "vent",
    values: &["0", "1"],
    default: "0",
}];

/// How far in front of the wall the conduits run.
const CONDUIT_Z: f64 = 0.095;
/// The radius every conduit bends at.
pub const CONDUIT_BEND: f64 = 0.08;
/// How far a middle conduit jogs sideways on its way up.
const CONDUIT_JOG: f64 = 0.06;

/// The panel's width and height, and how many conduits it carries.
fn panel_dims(ask: &Ask<'_>) -> (f64, f64, usize) {
    let w = ask.float("width").clamp(0.9, 1.4);
    let h = ask.float("height").clamp(1.2, 1.8);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a count of at most five"
    )]
    let room = 3 + ((w - 0.9) / 0.2).floor().max(0.0) as usize;
    let count = usize::try_from(ask.int("conduits").clamp(3, 5))
        .unwrap_or(3)
        .min(room);
    (w, h, count)
}

/// Each conduit's corners and radius: the two outer ones straight up and out of the top, the
/// middle ones from the bottom box up to the top box with a jog bent at [`CONDUIT_BEND`].
fn conduit_runs(ask: &Ask<'_>) -> Vec<(Vec<[f64; 3]>, f64)> {
    let (w, h, count) = panel_dims(ask);
    let mut rng = ask.stream("conduits");
    #[allow(clippy::cast_precision_loss, reason = "five conduits")]
    let step = (w - 0.26) / (count - 1) as f64;
    (0..count)
        .map(|k| {
            #[allow(clippy::cast_precision_loss, reason = "five conduits")]
            let x = -w * 0.5 + 0.13 + step * k as f64;
            let radius = rng.range(0.02, 0.035);
            let z = CONDUIT_Z;
            let corners = if k == 0 || k + 1 == count {
                vec![[x, 0.2, z], [x, h, z]]
            } else {
                let y = 0.3 * h + rng.range(-0.04, 0.04);
                vec![
                    [x, 0.2, z],
                    [x, y, z],
                    [x + CONDUIT_JOG, y + CONDUIT_JOG, z],
                    [x + CONDUIT_JOG, 0.75 * h, z],
                ]
            };
            (corners, radius)
        })
        .collect()
}

/// The spines a wall panel's conduits are swept along, for a request.
///
/// # Errors
///
/// What [`Spine3D::filleted`] refuses.
pub fn panel_conduits(request: &ThingRequest) -> Result<Vec<Spine3D>, ValidationError> {
    let family = wall_panel();
    let ask = family_ask(&family, request)?;
    conduit_runs(&ask)
        .into_iter()
        .map(|(corners, _)| conduit_spine(&corners))
        .collect()
}

fn conduit_spine(corners: &[[f64; 3]]) -> Result<Spine3D, ValidationError> {
    if corners.len() > 2 {
        Spine3D::filleted(corners.iter().copied(), CONDUIT_BEND, 6)
    } else {
        Ok(Spine3D::polyline(corners.iter().copied()))
    }
}

/// `scifi:wall-panel`: a back plate of three seamed sections carrying conduits between a
/// bottom and a top junction box, two of them running out of its top, with a valve wheel, a
/// gauge, a label and, when `vent = 1`, a louvred vent.
fn wall_panel() -> Made {
    Made {
        id: "scifi:wall-panel",
        kind: "service-panel",
        class: ThingClass::furniture(),
        params: PANEL_PARAMS,
        states: PANEL_STATES,
        variants: 4,
        tags: &[],
        size: |ask| {
            let (w, h, _) = panel_dims(ask);
            [w, h, CONDUIT_Z + 0.092]
        },
        build: panel_build,
        hook: None,
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "plate, vent, conduits, boxes, valve and gauge"
)]
fn panel_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let (w, h, _) = panel_dims(ask);
    let (x0, x1) = (-w * 0.5, w * 0.5);
    let seg = if ask.merged { 1 } else { 2 };
    let vent = ask.state("vent") == "1";
    let mut built = Built::default();
    let third = w / 3.0;
    let mut plate = Vec::new();
    for k in 0..3 {
        let a = x0 + third * f64::from(k) + if k == 0 { 0.0 } else { 0.0015 };
        let b = x0 + third * f64::from(k + 1) - if k == 2 { 0.0 } else { 0.0015 };
        let mut section = rounded([a, 0.0, 0.0], [b, h, 0.04], 0.008, seg);
        if vent && k == 1 {
            section = section.subtract(cube([-0.25, 0.32, -0.01], [0.25, 0.62, 0.05]));
        }
        plate.push(section);
    }
    built
        .fine
        .push(boxed("plate", join(plate), "steel").cut_material("void"));
    if vent {
        built.fine.push(boxed(
            "vent-back",
            cube([-0.252, 0.316, 0.002], [0.252, 0.624, 0.006]),
            "void",
        ));
        let slats = join((0..8).map(|k| {
            let y = 0.34 + 0.034 * f64::from(k);
            moved(
                cube([-0.25, -0.006, -0.016], [0.25, 0.006, 0.016]),
                Pose::at([0.0, y, 0.022]).rotated(DQuat::from_rotation_x(0.6)),
            )
        }));
        built.fine.push(boxed("vent-slats", slats, "steel"));
    }
    let runs = conduit_runs(ask);
    let n = if ask.merged { 6 } else { 12 };
    let mut conduits = Vec::new();
    for (corners, radius) in &runs {
        conduits.push(Geometry::sweep_curve(
            Profile2D::circle(*radius, n),
            conduit_spine(corners)?,
        ));
    }
    built
        .fine
        .push(swept("conduits", join(conduits), "conduit"));
    let middle_x: Vec<f64> = runs[1..runs.len() - 1]
        .iter()
        .map(|(c, _)| c[0][0])
        .collect();
    let (first, last) = (middle_x[0], middle_x[middle_x.len() - 1]);
    let top_y = 0.75 * h;
    let mut boxes = vec![
        rounded(
            [x0 + 0.05, 0.1, 0.035],
            [x1 - 0.05, 0.26, CONDUIT_Z + 0.05],
            0.012,
            seg,
        ),
        rounded(
            [first - 0.075, top_y - 0.06, 0.035],
            [last + CONDUIT_JOG + 0.075, top_y + 0.09, CONDUIT_Z + 0.05],
            0.012,
            seg,
        ),
    ];
    // The outer conduits' clamps where they pass the top box's height.
    for (corners, radius) in [&runs[0], &runs[runs.len() - 1]] {
        let x = corners[0][0];
        boxes.push(rounded(
            [x - radius - 0.012, top_y - 0.02, 0.035],
            [x + radius + 0.012, top_y + 0.02, CONDUIT_Z + radius + 0.008],
            0.004,
            1,
        ));
    }
    built
        .fine
        .push(boxed("boxes", join(boxes), "case").collision(Collision::Bounds));
    // The valve wheel on the top box, the gauge beside it.
    let front = CONDUIT_Z + 0.05;
    let xv = first + 0.02;
    let (wheel_y, wheel_z) = (top_y + 0.015, front + 0.03);
    let mut wheel = vec![
        torus(
            [xv, wheel_y, wheel_z],
            [0.0, 0.0, 1.0],
            0.07,
            0.008,
            [ask.segs(24), if ask.merged { 4 } else { 6 }],
        ),
        post(
            [xv, wheel_y, front - 0.005],
            [xv, wheel_y, wheel_z + 0.012],
            0.014,
            if ask.merged { 6 } else { 10 },
        ),
    ];
    for k in 0..4 {
        let a = FRAC_PI_2 * f64::from(k) + 0.4;
        wheel.push(post(
            [xv, wheel_y, wheel_z],
            [xv + 0.07 * a.cos(), wheel_y + 0.07 * a.sin(), wheel_z],
            0.005,
            6,
        ));
    }
    built.fine.push(swept("valve", join(wheel), "status_red"));
    let xg = last + CONDUIT_JOG - 0.02;
    let gauge = turned(
        vec![
            [0.0, 0.0],
            [0.05, 0.0],
            [0.052, 0.014],
            [0.046, 0.02],
            [0.0, 0.02],
        ],
        ask.segs(16),
        [0.0, 0.0, 0.0],
    )
    .placed(Pose::at([xg, top_y + 0.015, front]).rotated(DQuat::from_rotation_x(FRAC_PI_2)));
    built.fine.push(round("gauge", gauge, "anodised"));
    let cell = screen_cell(ask);
    built.fine.push(
        boxed(
            "gauge-face",
            cube(
                [xg - 0.035, top_y - 0.02, front + 0.019],
                [xg + 0.035, top_y + 0.05, front + 0.0215],
            ),
            "screen_atlas",
        )
        .uv_transform(screen_map(
            cell,
            [xg - 0.035, top_y - 0.02],
            [xg + 0.035, top_y + 0.05],
        )),
    );
    built.fine.push(boxed(
        "label",
        cube(
            [x0 + 0.1, 0.14, front - 0.001],
            [x0 + 0.3, 0.2, front + 0.002],
        ),
        "label",
    ));

    built.middle.push(boxed(
        "plate-light",
        cube([x0, 0.0, 0.0], [x1, h, 0.04]),
        "steel",
    ));
    built.middle.push(boxed(
        "conduits-light",
        join(runs.iter().map(|(corners, radius)| {
            let x = corners[0][0];
            let top = corners[corners.len() - 1][1];
            cube(
                [x - radius, 0.2, CONDUIT_Z - radius],
                [x + radius, top, CONDUIT_Z + radius],
            )
        })),
        "conduit",
    ));
    built.middle.push(boxed(
        "boxes-light",
        join([
            cube([x0 + 0.05, 0.1, 0.035], [x1 - 0.05, 0.26, front]),
            cube(
                [first - 0.075, top_y - 0.06, 0.035],
                [last + CONDUIT_JOG + 0.075, top_y + 0.09, front],
            ),
        ]),
        "case",
    ));
    built.coarse.push(boxed(
        "panel-far",
        cube([x0, 0.0, 0.0], [x1, h, front]),
        "steel",
    ));
    Ok(built)
}

/// A request read by `family`'s scaffold, for this file's helpers.
fn family_ask<'a>(family: &'a Made, request: &'a ThingRequest) -> Result<Ask<'a>, ValidationError> {
    family.read(request)
}

// ------------------------------------------------------------------ floor light

/// `scifi:floor-light`: a light strip let into the deck in a flush frame.
fn floor_light() -> Made {
    Made {
        id: "scifi:floor-light",
        kind: "floor-light",
        class: ThingClass::small(),
        params: ONLY_DETAIL,
        states: NO_STATES,
        variants: 1,
        tags: &["light"],
        size: |_| [0.6, 0.012, 0.08],
        build: |ask| {
            let mut built = Built::default();
            let frame = if ask.merged {
                cube([-0.3, 0.0, 0.0], [0.3, 0.008, 0.08])
            } else {
                rounded([-0.3, 0.0, 0.0], [0.3, 0.012, 0.08], 0.003, 1)
                    .subtract(cube([-0.28, 0.006, 0.015], [0.28, 0.02, 0.065]))
            };
            built
                .fine
                .push(boxed("frame", frame, "anodised").cut_material("void"));
            let strip_top = if ask.merged { 0.01 } else { 0.009 };
            built.fine.push(boxed(
                "strip",
                cube([-0.28, 0.003, 0.015], [0.28, strip_top, 0.065]),
                "glow",
            ));
            built.middle.push(boxed(
                "frame-light",
                cube([-0.3, 0.0, 0.0], [0.3, 0.008, 0.08]),
                "anodised",
            ));
            built.middle.push(boxed(
                "strip-light",
                cube([-0.28, 0.004, 0.015], [0.28, 0.01, 0.065]),
                "glow",
            ));
            built.coarse.push(boxed(
                "floor-light-far",
                cube([-0.3, 0.0, 0.0], [0.3, 0.01, 0.08]),
                "glow",
            ));
            Ok(built)
        },
        hook: None,
    }
}

// ------------------------------------------------------------------ cable

/// A cable hung from `a` to `b`, sagging `sag` at its middle, `radius` thick, with a moulded
/// plug at each end: what the hab pod runs from its wall panel to its ceiling.
pub fn cable(a: [f64; 3], b: [f64; 3], sag: f64, radius: f64) -> Geometry {
    let spine = Spine3D::catenary(a, b, sag, 20);
    let points = spine.evaluate("cable").unwrap_or_else(|_| vec![a, b]);
    let tangent = |from: [f64; 3], to: [f64; 3]| {
        (DVec3::from_array(to) - DVec3::from_array(from)).normalize_or(DVec3::Y)
    };
    let plug = |at: [f64; 3], along: DVec3| {
        let rot = DQuat::from_rotation_arc(DVec3::Y, along);
        turned(
            vec![
                [0.0, -0.01],
                [radius * 2.2, -0.01],
                [radius * 2.4, 0.0],
                [radius * 2.4, 0.03],
                [radius * 1.4, 0.05],
                [0.0, 0.05],
            ],
            12,
            [0.0, 0.0, 0.0],
        )
        .placed(Pose::at(at).rotated(rot))
    };
    let n = points.len();
    join([
        Geometry::sweep_curve(Profile2D::circle(radius, 8), spine),
        plug(a, tangent(points[0], points[1]) * -1.0),
        plug(b, tangent(points[n - 1], points[n - 2]) * -1.0),
    ])
}

// ------------------------------------------------------------------ railing

/// The railing's height to its top rail, its mid rail, and its posts' and rails' radii.
const RAIL_HEIGHT: f64 = 1.05;
const RAIL_MID: f64 = 0.52;
const STANCHION: f64 = 0.025;
const RAIL: f64 = 0.02;
/// The steepest grade the railing rakes up; past it, each bay's rails are level.
const RAIL_GRADE: f64 = 0.05;
/// The feature sizes a run's elements are kept to: level 0's, then level 1's.
const RUN_FINE: f64 = 0.2;
const RUN_MIDDLE: f64 = 1.0;

/// A run element drawn at level 0 only.
fn run_fine(element: Element) -> Element {
    element.lod_size(RUN_FINE)
}

/// A run element drawn at level 1 only.
fn run_middle(element: Element) -> Element {
    element
        .stand_in(StandIn::from_size(RUN_FINE))
        .lod_size(RUN_MIDDLE)
}

/// A run element drawn from level 2 on.
fn run_coarse(element: Element) -> Element {
    element.stand_in(StandIn::from_size(RUN_MIDDLE))
}

/// `scifi:railing`: steel stanchions on base plates, a top and a mid rail of tube and a kick
/// plate, raked up a gentle grade and stepped level past it; a gate is a hinged frame of bent
/// tube with a latch.
pub struct Railing;

impl Railing {
    /// The heights of a bay's rails at its two ends over their ground: raked, or level at
    /// the higher end past [`RAIL_GRADE`].
    fn rail_heights(bay: &Bay, over: f64) -> (f64, f64) {
        if bay.grade.abs() <= RAIL_GRADE {
            (bay.from.y + over, bay.to.y + over)
        } else {
            let y = bay.from.y.max(bay.to.y) + over;
            (y, y)
        }
    }
}

impl RunStyle for Railing {
    fn id(&self) -> &str {
        "scifi:railing"
    }

    fn slots(&self) -> &[&str] {
        &["steel", "anodised", "status_green"]
    }

    fn max_grade(&self) -> f64 {
        RAIL_GRADE
    }

    fn post(&self, station: &Station, _: &mut SplitMix64) -> Vec<Element> {
        let at = station.at;
        let top = at.y + RAIL_HEIGHT;
        let tube = join([
            post([at.x, station.low, at.z], [at.x, top, at.z], STANCHION, 12),
            turned(
                vec![
                    [0.0, -0.002],
                    [STANCHION + 0.003, -0.002],
                    [STANCHION + 0.002, 0.008],
                    [0.012, 0.022],
                    [0.0, 0.026],
                ],
                12,
                [at.x, top, at.z],
            ),
        ]);
        let plate = moved(
            rounded([-0.06, 0.0, -0.06], [0.06, 0.012, 0.06], 0.004, 1),
            Pose::at([at.x, at.y, at.z]).rotated(DQuat::from_rotation_y(station.heading)),
        );
        vec![
            run_fine(round("stanchion", tube, "steel").collision(Collision::Bounds)),
            run_fine(boxed("plate", plate, "anodised")),
            run_middle(round(
                "stanchion-light",
                post([at.x, station.low, at.z], [at.x, top, at.z], STANCHION, 6),
                "steel",
            )),
            run_coarse(boxed(
                "stanchion-far",
                cube(
                    [at.x - STANCHION, station.low, at.z - STANCHION],
                    [at.x + STANCHION, top, at.z + STANCHION],
                ),
                "steel",
            )),
        ]
    }

    fn bay(&self, bay: &Bay, _: &mut SplitMix64) -> Vec<Element> {
        let rail = |over: f64, n: u32, r: f64| {
            let (a, b) = Self::rail_heights(bay, over);
            post([bay.from.x, a, bay.from.z], [bay.to.x, b, bay.to.z], r, n)
        };
        // The kick plate follows the ground from post to post, 2 cm off it.
        let along = DVec2::new(bay.to.x - bay.from.x, bay.to.z - bay.from.z);
        let dir = along.normalize_or(DVec2::X);
        let side = DVec2::new(-dir.y, dir.x) * 0.003;
        let inset = dir * STANCHION;
        let foot = |p: DVec3, sign: f64| {
            let q = DVec2::new(p.x, p.z) + inset * sign;
            [[q.x + side.x, q.y + side.y], [q.x - side.x, q.y - side.y]]
                .map(|[x, z]| [x, p.y + 0.02, z])
        };
        let mut kick = Vec::new();
        for (p, sign) in [(bay.from, 1.0), (bay.to, -1.0)] {
            for point in foot(p, sign) {
                kick.push(point);
                kick.push([point[0], point[1] + 0.12, point[2]]);
            }
        }
        let n = 10;
        vec![
            run_fine(round(
                "rails",
                join([rail(RAIL_HEIGHT - 0.03, n, RAIL), rail(RAIL_MID, n, RAIL)]),
                "steel",
            )),
            run_fine(boxed("kick", Geometry::hull(kick.clone()), "anodised")),
            run_middle(round(
                "rails-light",
                join([rail(RAIL_HEIGHT - 0.03, 4, RAIL), rail(RAIL_MID, 4, RAIL)]),
                "steel",
            )),
            run_middle(boxed("kick-light", Geometry::hull(kick), "anodised")),
            run_coarse(boxed(
                "rail-far",
                rail(RAIL_HEIGHT - 0.03, 3, RAIL * 1.5),
                "steel",
            )),
        ]
    }

    fn gate(
        &self,
        gate: &Gate,
        _: &mut SplitMix64,
    ) -> Result<(Vec<Element>, Vec<Joint>), ValidationError> {
        let along = DVec2::new(gate.to.x - gate.from.x, gate.to.z - gate.from.z);
        let width = along.length();
        let heading = (-along.y).atan2(along.x);
        let id = format!("gate-{}", gate.id);
        let leaves: Vec<(String, DVec3, f64, f64)> = match gate.kind {
            GateKind::Single { hinge_at_start } => {
                if hinge_at_start {
                    vec![(id, gate.from, 0.0, width)]
                } else {
                    vec![(id, gate.to, PI, width)]
                }
            }
            GateKind::Double => vec![
                (format!("{id}-a"), gate.from, 0.0, width * 0.5),
                (format!("{id}-b"), gate.to, PI, width * 0.5),
            ],
        };
        let mut elements = Vec::new();
        let mut joints = Vec::new();
        for (joint, hinge, turn, span) in leaves {
            let frame = Pose::at(hinge.to_array()).rotated(DQuat::from_rotation_y(heading + turn));
            // In the leaf's frame: the hinge on the post at x = 0, the leaf along +X.
            let (a, b) = (0.07, span - 0.04);
            let (y0, y1) = (0.12, RAIL_HEIGHT - 0.03);
            let tube = Geometry::sweep_curve_closed(
                Profile2D::circle(RAIL, 10),
                Spine3D::filleted(
                    [
                        [(a + b) * 0.5, y0, 0.0],
                        [a, y0, 0.0],
                        [a, y1, 0.0],
                        [b, y1, 0.0],
                        [b, y0, 0.0],
                    ],
                    0.06,
                    6,
                )?,
            );
            let mid = post([a, RAIL_MID, 0.0], [b, RAIL_MID, 0.0], RAIL * 0.8, 8);
            let latch = rounded(
                [b - 0.02, y1 - 0.2, -0.03],
                [b + 0.015, y1 - 0.14, 0.03],
                0.004,
                1,
            );
            let knuckles = join([0.3, RAIL_HEIGHT - 0.2].map(|y| {
                join([
                    post([0.0, y, 0.0], [a, y, 0.0], 0.008, 8),
                    Geometry::cylinder(0.014, 0.06, 10).placed(Pose::at([0.05, y - 0.03, 0.0])),
                ])
            }));
            let leaf = moved(join([tube, mid]), frame);
            elements.push(run_fine(
                swept("leaf", leaf.clone(), "steel").on_joint(&joint),
            ));
            elements.push(run_fine(
                boxed("latch", moved(latch, frame), "status_green").on_joint(&joint),
            ));
            elements.push(run_fine(swept(
                "hinges",
                moved(knuckles, frame),
                "anodised",
            )));
            elements.push(run_middle(boxed(
                "leaf-light",
                moved(cube([a, y0, -RAIL], [b, y1, RAIL]), frame),
                "steel",
            )));
            joints.push(Joint::hinge(joint, frame, Axis::Y, [-1.75, 1.75]));
        }
        Ok((elements, joints))
    }
}
