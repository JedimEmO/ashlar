//! `scifi:seat`: a fixed console seat on a pedestal, and a mess bench seat on
//! a plinth, each padded with a sewn cushion and with a `top` socket on the
//! pad.
//!
//! A station's seats are bolted to the deck, so neither has legs to knock
//! over or a joint to turn. The padding is [`ashlar_cloth::cushion()`], the
//! shell the cabin's flip seat and the bunk's pillow are made of: buttoned
//! down, dented where someone sits and wrinkled along its seam. The pads wear
//! `curtain_dark`, a dark fabric in the showcase and the station's grey-blue
//! ripstop in a station room, and the frames wear the sci-fi steel.

#![allow(
    clippy::unnecessary_wraps,
    reason = "every family's build is the one fn pointer the scaffold calls"
)]

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use ashlar::glam::DQuat;
use ashlar::{Collision, Geometry, Pose, Socket, SocketSurface, ValidationError};
use ashlar_cloth::{CushionSpec, Dent, cushion};
use ashlar_things::{Family, ParamRange, ParamSpec, StateSpec, ThingClass};

use super::hearth::{Ask, Built, DETAIL, Made, boxed, join, post, round, swept};
use super::{cube, rounded};

/// The seat families: one, in two forms.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![Arc::new(seat())]
}

const SEAT_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "form",
        range: ParamRange::Choice(&["console", "bench"]),
        doc: "a console seat on a pedestal with a back and arms, or a mess bench seat",
    },
    ParamSpec {
        name: "length",
        range: ParamRange::Float([1.0, 1.6]),
        doc: "a bench's length, metres; a console seat ignores it",
    },
    DETAIL,
];

const NO_STATES: &[StateSpec] = &[];

/// A console seat: across, up and deep.
pub const CONSOLE: [f64; 3] = [0.56, 1.0, 0.58];
/// A bench seat's height to its board and its depth.
pub const BENCH: [f64; 2] = [0.4, 0.42];
/// The console seat's pan, under its pad.
const PAN: f64 = 0.44;
/// How thick a pad is in the middle.
const PAD: f64 = 0.065;

/// Whether the request is a bench.
fn is_bench(ask: &Ask<'_>) -> bool {
    ask.choice("form") == "bench"
}

/// A bench's length from its request.
fn bench_length(ask: &Ask<'_>) -> f64 {
    ask.float("length").clamp(1.0, 1.6)
}

fn seat_size(ask: &Ask<'_>) -> [f64; 3] {
    if is_bench(ask) {
        [bench_length(ask), BENCH[0] + PAD + 0.006, BENCH[1]]
    } else {
        CONSOLE
    }
}

/// `scifi:seat`.
fn seat() -> Made {
    Made {
        id: "scifi:seat",
        kind: "seat",
        class: ThingClass::furniture(),
        params: SEAT_PARAMS,
        states: NO_STATES,
        variants: 3,
        tags: &["seat"],
        size: seat_size,
        build: seat_build,
        hook: None,
    }
}

fn seat_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    if is_bench(ask) {
        bench_build(ask)
    } else {
        console_build(ask)
    }
}

/// A pad `size` in plan, its bottom at `y = 0` and centred: buttoned in a
/// grid of `buttons`, dented in the middle where it is sat on, coarser and
/// plain when merged.
fn pad(
    ask: &Ask<'_>,
    size: [f64; 2],
    buttons: [u32; 2],
    seed: u64,
) -> Result<Geometry, ValidationError> {
    let [nx, nz] = buttons;
    let tufts = if ask.merged {
        Vec::new()
    } else {
        (0..nx)
            .flat_map(|i| {
                (0..nz).map(move |j| {
                    [
                        size[0] * ((f64::from(i) + 0.5) / f64::from(nx) - 0.5) * 0.9,
                        size[1] * ((f64::from(j) + 0.5) / f64::from(nz) - 0.5) * 0.8,
                    ]
                })
            })
            .collect()
    };
    let (geometry, _) = cushion(&CushionSpec {
        size,
        corner: 0.04,
        height: PAD,
        edge: 0.04,
        fullness: 0.72,
        pinch: 0.08,
        tufts,
        tuft_depth: 0.011,
        dents: vec![Dent {
            at: [0.0, 0.0],
            radius: size[0].min(size[1]) * 0.4,
            depth: 0.012,
        }],
        resolution: if ask.merged { 0.035 } else { 0.014 },
        wrinkle: if ask.merged { 0.0 } else { 0.0018 },
        seed,
        ..CushionSpec::default()
    })?;
    Ok(geometry)
}

/// The console seat: a disc bolted to the deck, a column, a pan with a pad,
/// a back with its own pad on a spine, and two arms with rubber tops.
fn console_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let [w, h, d] = CONSOLE;
    let (x0, x1) = (-w * 0.5, w * 0.5);
    let z = 0.33;
    let n = ask.segs(28);
    let seg = if ask.merged { 1 } else { 2 };
    let mut built = Built::default();
    let mut base = vec![
        Geometry::cylinder(0.21, 0.025, n).placed(Pose::at([0.0, 0.0, z])),
        Geometry::cylinder(0.045, PAN - 0.04, ask.segs(16)).placed(Pose::at([0.0, 0.02, z])),
        Geometry::cylinder(0.07, 0.03, ask.segs(20)).placed(Pose::at([0.0, PAN - 0.06, z])),
    ];
    if !ask.merged {
        // The bolts that hold it to the deck, and the gas spring's collar.
        for k in 0..4 {
            let a = FRAC_PI_2 * f64::from(k) + 0.4;
            base.push(Geometry::cylinder(0.012, 0.012, 8).placed(Pose::at([
                0.16 * a.cos(),
                0.025,
                z + 0.16 * a.sin(),
            ])));
        }
        base.push(Geometry::cylinder(0.055, 0.04, 16).placed(Pose::at([0.0, 0.2, z])));
    }
    built
        .fine
        .push(round("pedestal", join(base), "steel").collision(Collision::Bounds));
    // The pan, and the spine from its back up to the back's shell.
    let pan = join([
        rounded(
            [x0 + 0.02, PAN - 0.035, 0.08],
            [x1 - 0.02, PAN, d],
            0.012,
            seg,
        ),
        rounded([-0.035, PAN - 0.03, 0.015], [0.035, 0.66, 0.085], 0.01, seg),
    ]);
    built
        .fine
        .push(boxed("pan", pan, "case").collision(Collision::Bounds));
    built.fine.push(swept(
        "seat-pad",
        pad(ask, [0.46, 0.44], [3, 3], ask.request.seed)?.placed(Pose::at([
            0.0,
            PAN,
            0.08 + (d - 0.08) * 0.5,
        ])),
        "curtain_dark",
    ));
    // The back: a moulded shell from 0.55 m to the top, and its pad on its face.
    built.fine.push(boxed(
        "back",
        rounded([-0.25, 0.55, 0.0], [0.25, h, 0.06], 0.02, seg),
        "case",
    ));
    let back_pad = pad(ask, [0.42, 0.38], [3, 2], ask.request.seed ^ 0x5eed)?.placed(
        Pose::at([0.0, 0.55 + (h - 0.55) * 0.5, 0.06]).rotated(DQuat::from_rotation_x(FRAC_PI_2)),
    );
    built.fine.push(swept("back-pad", back_pad, "curtain_dark"));
    arms(ask, &mut built);
    built.sockets.push(Socket::surface(
        "top",
        Pose::at([0.0, PAN + PAD, 0.08 + (d - 0.08) * 0.5]),
        SocketSurface::new([0.34, 0.3]).clear(0.4),
    ));
    built.middle.push(boxed(
        "seat-light",
        join([
            cube([-0.2, 0.0, z - 0.2], [0.2, 0.03, z + 0.2]),
            cube([-0.05, 0.03, z - 0.05], [0.05, PAN - 0.04, z + 0.05]),
            cube([x0, PAN - 0.04, 0.08], [x1, PAN + PAD - 0.01, d]),
            cube([-0.25, PAN - 0.04, 0.0], [0.25, h, 0.1]),
        ]),
        "case",
    ));
    built.coarse.push(boxed(
        "seat-far",
        join([
            cube([x0, 0.0, 0.08], [x1, PAN + PAD - 0.01, d]),
            cube([-0.25, PAN - 0.04, 0.0], [0.25, h, 0.08]),
        ]),
        "case",
    ));
    Ok(built)
}

/// A console seat's arms: a tube up each side from the pan and a rubber
/// pad along its top.
fn arms(ask: &Ask<'_>, built: &mut Built) {
    let [w, _, _] = CONSOLE;
    let (x0, x1) = (-w * 0.5, w * 0.5);
    let seg = if ask.merged { 1 } else { 2 };
    let mut arms = Vec::new();
    let mut tops = Vec::new();
    for side in [-1.0, 1.0] {
        let x = side * (w * 0.5 - 0.022);
        for z in [0.16, 0.44] {
            arms.push(post([x, PAN - 0.02, z], [x, 0.63, z], 0.012, ask.segs(10)));
        }
        let (a, b) = if side < 0.0 {
            (x0, x0 + 0.044)
        } else {
            (x1 - 0.044, x1)
        };
        tops.push(rounded([a, 0.63, 0.12], [b, 0.665, 0.52], 0.012, seg));
    }
    built.fine.push(boxed("arms", join(arms), "steel"));
    built
        .fine
        .push(boxed("arm-pads", join(tops), "rubber").collision(Collision::Bounds));
}

/// The bench seat: a plinth bolted down with a rubber kick at its foot, a
/// steel board over it and a long pad on the board.
fn bench_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let [l, _, d] = seat_size(ask);
    let (x0, x1) = (-l * 0.5, l * 0.5);
    let board = BENCH[0];
    let seg = if ask.merged { 1 } else { 2 };
    let mut built = Built::default();
    let mut plinth = vec![rounded(
        [x0 + 0.05, 0.06, 0.05],
        [x1 - 0.05, board - 0.03, d - 0.08],
        0.01,
        seg,
    )];
    if !ask.merged {
        // Pressed ribs down the plinth's face, about one every 0.2 m.
        let ribs: u32 = if l > 1.3 { 7 } else { 5 };
        for k in 0..ribs {
            let x = x0 + 0.1 + (l - 0.2) * f64::from(k) / f64::from(ribs - 1);
            plinth.push(rounded(
                [x - 0.012, 0.09, d - 0.085],
                [x + 0.012, board - 0.06, d - 0.075],
                0.004,
                1,
            ));
        }
    }
    built
        .fine
        .push(boxed("plinth", join(plinth), "case").collision(Collision::Bounds));
    built.fine.push(boxed(
        "kick",
        rounded(
            [x0 + 0.07, 0.0, 0.07],
            [x1 - 0.07, 0.065, d - 0.1],
            0.008,
            seg,
        ),
        "rubber",
    ));
    built.fine.push(
        boxed(
            "board",
            rounded([x0, board - 0.035, 0.0], [x1, board, d], 0.01, seg),
            "steel",
        )
        .collision(Collision::Bounds),
    );
    let buttons = if l > 1.3 { [5, 2] } else { [4, 2] };
    built.fine.push(swept(
        "pad",
        pad(ask, [l - 0.04, d - 0.04], buttons, ask.request.seed)?.placed(Pose::at([
            0.0,
            board,
            d * 0.5,
        ])),
        "curtain_dark",
    ));
    built.sockets.push(Socket::surface(
        "top",
        Pose::at([0.0, board + PAD, d * 0.5]),
        SocketSurface::new([l - 0.2, d - 0.14]).clear(0.4),
    ));
    built.middle.push(boxed(
        "bench-light",
        join([
            cube([x0 + 0.05, 0.0, 0.05], [x1 - 0.05, board - 0.03, d - 0.08]),
            cube([x0, board - 0.035, 0.0], [x1, board + PAD - 0.01, d]),
        ]),
        "case",
    ));
    built.coarse.push(boxed(
        "bench-far",
        cube([x0, 0.0, 0.0], [x1, board + PAD - 0.01, d]),
        "case",
    ));
    Ok(built)
}
