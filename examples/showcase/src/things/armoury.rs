//! The keep: spear racks, shields, braziers, torch sconces and wall chains.
//!
//! These are the guard room's and the armoury's things. The keep's long tables and forms,
//! its banners, sacks and barrels are the village families; what is here is what only a
//! keep has. Each family is a [`Made`](super::hearth) of the hearth file's scaffold.
//!
//! Each family here is registered by [`super::families`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].

#![allow(
    clippy::unnecessary_wraps,
    reason = "every family's build is the one fn pointer the scaffold calls, and some cannot fail"
)]

use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    Collision, Element, Geometry, LoftStation, Pose, Profile2D, Spine3D, ValidationError,
};
use ashlar_things::{Family, ParamRange, ParamSpec, StateSpec, ThingClass};

use super::hearth::{
    Ask, Built, DETAIL, Made, bent, boxed, circle, join, moved, post, round, swept, torus, turned,
};
use super::{cube, rounded, shapes};

/// Every family of this file.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![
        Arc::new(weapon_rack()),
        Arc::new(shield()),
        Arc::new(brazier()),
        Arc::new(torch_sconce()),
        Arc::new(chain()),
    ]
}

/// Each slot this file's families wear, and the showcase material it is bound to.
pub const SLOTS: &[(&str, &str)] = &[
    ("pitch", "showcase:torch-pitch"),
    ("painted", "showcase:painted-board"),
    ("coals", "showcase:coals"),
];

const NO_STATES: &[StateSpec] = &[];
const ONLY_DETAIL: &[ParamSpec] = &[DETAIL];

// ------------------------------------------------------------------ weapon rack

const RACK_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([1.0, 1.4]),
        doc: "across the uprights, metres",
    },
    ParamSpec {
        name: "spears",
        range: ParamRange::Int([4, 8]),
        doc: "how many spears stand in it",
    },
    DETAIL,
];

/// How far in front of the wall the spears stand.
const SPEAR_Z: f64 = 0.245;
/// The height of the rack's top rail.
const RACK_RAIL: f64 = 1.5;

/// `keep:weapon-rack`: two uprights on a plinth, a top rail with a cradle for each spear and
/// a lower rail with cups, and the spears standing in it with leaf heads and iron sockets.
fn weapon_rack() -> Made {
    Made {
        id: "keep:weapon-rack",
        kind: "weapon-rack",
        class: ThingClass::furniture(),
        params: RACK_PARAMS,
        states: NO_STATES,
        variants: 3,
        tags: &[],
        size: |ask| [ask.float("width").clamp(1.0, 1.4), 2.2, 0.45],
        build: weapon_rack_build,
        hook: None,
    }
}

#[allow(clippy::too_many_lines, reason = "the rack, then each spear")]
fn weapon_rack_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let w = ask.float("width").clamp(1.0, 1.4);
    let count = u32::try_from(ask.int("spears").clamp(4, 8)).unwrap_or(4);
    let (x0, x1) = (-w * 0.5, w * 0.5);
    let seg = if ask.merged { 1 } else { 2 };
    let round_n = ask.segs(16);
    let shaft_n = if ask.merged { 6 } else { 10 };
    let xs: Vec<f64> = (0..count)
        .map(|k| {
            let inner = w - 0.3;
            x0 + 0.15 + inner * (f64::from(k) + 0.5) / f64::from(count)
        })
        .collect();
    let mut frame = vec![rounded([x0, 0.0, 0.0], [x1, 0.09, 0.45], 0.012, seg)];
    for side in [-1.0, 1.0] {
        let x = side * (w * 0.5 - 0.06);
        frame.push(rounded(
            [x - 0.03, 0.085, 0.02],
            [x + 0.03, 1.7, 0.1],
            0.008,
            seg,
        ));
        frame.push(rounded(
            [x - 0.036, 1.69, 0.014],
            [x + 0.036, 1.72, 0.106],
            0.006,
            seg,
        ));
    }
    // The top rail: a board in plan with a half-round cradle cut into its front edge for
    // each spear.
    let notch = 0.019;
    let (rx0, rx1) = (x0 + 0.05, x1 - 0.05);
    let mut outline = vec![[rx0, 0.02], [rx1, 0.02], [rx1, SPEAR_Z]];
    for x in xs.iter().rev() {
        outline.push([x + notch, SPEAR_Z]);
        for k in 1..8 {
            let a = std::f64::consts::PI * f64::from(k) / 8.0;
            outline.push([x + notch * a.cos(), SPEAR_Z - notch * a.sin()]);
        }
        outline.push([x - notch, SPEAR_Z]);
    }
    outline.push([rx0, SPEAR_Z]);
    let rail = Geometry::extrude(outline, 0.045)
        .with_cap_bevel(ashlar::CapBevel::fillet(
            0.004,
            if ask.merged { 1 } else { 2 },
        ))
        .placed(Pose::at([0.0, RACK_RAIL, 0.0]));
    let lower = rounded([rx0, 0.3, 0.02], [rx1, 0.33, SPEAR_Z - 0.02], 0.006, seg);
    let mut built = Built::default();
    built
        .fine
        .push(boxed("frame", join(frame), "furniture").collision(Collision::Bounds));
    built
        .fine
        .push(boxed("rails", join([rail, lower]), "furniture"));
    let cups = join(xs.iter().map(|x| {
        turned(
            // The cup's foot stands a millimetre over the rail's underside, so the two do not
            // fight on one plane.
            vec![
                [notch, 0.301],
                [0.027, 0.301],
                [0.029, 0.33],
                [0.027, 0.345],
                [notch, 0.345],
            ],
            round_n,
            [*x, 0.0, SPEAR_Z],
        )
    }));
    built.fine.push(round("cups", cups, "cast_iron"));

    // The spears, each from its butt on the plinth to the tip of its head.
    let mut rng = ask.stream("spears");
    let mut shafts = Vec::new();
    let mut irons = Vec::new();
    let (butt, socket) = (0.092, 1.9);
    for x in &xs {
        let lean = rng.range(-0.002, 0.002);
        shafts.push(Geometry::sweep_tapered(
            circle(0.016, shaft_n),
            [
                [*x, butt + 0.03, SPEAR_Z],
                [*x + lean, socket - 0.02, SPEAR_Z],
            ],
            0.82,
            0.0,
        ));
        if !ask.merged {
            irons.push(turned(
                vec![
                    [0.0, butt],
                    [0.0155, butt],
                    [0.0175, butt + 0.012],
                    [0.017, butt + 0.045],
                    [0.0, butt + 0.05],
                ],
                12,
                [*x, 0.0, SPEAR_Z],
            ));
        }
        irons.push(turned(
            vec![
                [0.0, socket - 0.07],
                [0.0145, socket - 0.07],
                [0.0155, socket - 0.06],
                [0.0135, socket - 0.01],
                [0.009, socket + 0.012],
                [0.0, socket + 0.014],
            ],
            round_n.min(12),
            [*x + lean, 0.0, SPEAR_Z],
        ));
        // A leaf head: widest a quarter of the way up, a midrib by its diamond section.
        let long = rng.range(0.2, 0.25);
        let wide = rng.range(0.042, 0.054);
        let turn = rng.range(-0.4, 0.4);
        let leaf = [
            (0.0, 0.011, 0.011),
            (0.26, wide, 0.01),
            (0.7, wide * 0.62, 0.007),
            (1.0, 0.002, 0.002),
        ];
        irons.push(
            Geometry::loft(leaf.iter().map(|(t, across, thick)| {
                LoftStation::at_y(
                    socket + 0.005 + long * t,
                    Profile2D::polygon([
                        [across * 0.5, 0.0],
                        [0.0, thick * 0.5],
                        [-across * 0.5, 0.0],
                        [0.0, -thick * 0.5],
                    ]),
                )
            }))
            .placed(Pose::at([*x + lean, 0.0, SPEAR_Z]).rotated(DQuat::from_rotation_y(turn))),
        );
    }
    built.fine.push(round("shafts", join(shafts), "furniture"));
    built.fine.push(boxed("heads", join(irons), "cast_iron"));

    let mut light = vec![
        cube([x0, 0.0, 0.0], [x1, 0.09, 0.45]),
        cube([rx0, RACK_RAIL, 0.02], [rx1, RACK_RAIL + 0.045, SPEAR_Z]),
        cube([rx0, 0.3, 0.02], [rx1, 0.33, SPEAR_Z]),
    ];
    for side in [-1.0, 1.0] {
        let x = side * (w * 0.5 - 0.06);
        light.push(cube([x - 0.03, 0.09, 0.02], [x + 0.03, 1.72, 0.1]));
    }
    built
        .middle
        .push(boxed("frame-light", join(light), "furniture"));
    built.middle.push(round(
        "spears-light",
        join(
            xs.iter()
                .map(|x| post([*x, butt, SPEAR_Z], [*x, socket + 0.2, SPEAR_Z], 0.016, 5)),
        ),
        "furniture",
    ));
    built.coarse.push(boxed(
        "rack-far",
        join([
            cube([x0, 0.0, 0.0], [x1, 0.09, 0.45]),
            cube([x0 + 0.03, 0.09, 0.02], [x1 - 0.03, 2.1, SPEAR_Z + 0.02]),
        ]),
        "furniture",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ shield

const SHIELD_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "form",
        range: ParamRange::Choice(&["round", "kite"]),
        doc: "a round boarded shield with a boss, or a kite curved about its length",
    },
    DETAIL,
];

const SHIELD_STATES: &[StateSpec] = &[StateSpec {
    name: "rest",
    values: &["hung", "lean"],
    default: "hung",
}];

/// How far a leaning shield tips back from upright, radians.
const SHIELD_TILT: f64 = 0.22;
/// How far the board's back stands off the wall on its strap.
const SHIELD_OFF: f64 = 0.02;
/// The rim's wire.
const SHIELD_RIM: f64 = 0.007;
/// The round shield's radius to the rim's middle.
const ROUND_R: f64 = 0.3;
/// The kite's half-width at its shoulders and its length, its sheet's thickness and the
/// radius it is curved to about its length.
const KITE: [f64; 4] = [0.25, 0.8, 0.012, 1.155];

/// The round shield's board, `[r, z]`: a dish 12 mm at the edge crowning to 44 mm.
const DISH: [[f64; 2]; 7] = [
    [0.0, 0.0],
    [0.296, 0.0],
    [ROUND_R, 0.004],
    [ROUND_R, 0.012],
    [0.22, 0.03],
    [0.12, 0.04],
    [0.0, 0.044],
];
/// The boss over the board's middle, `[r, z]`.
const BOSS: [[f64; 2]; 7] = [
    [0.0, 0.035],
    [0.075, 0.035],
    [0.075, 0.042],
    [0.068, 0.05],
    [0.05, 0.07],
    [0.025, 0.082],
    [0.0, 0.085],
];

/// The kite's half-width at `v`, 0 at its point and 1 at its top.
fn kite_half(v: f64) -> f64 {
    let [half, ..] = KITE;
    if v <= 0.75 {
        (half * (FRAC_PI_2 * v / 0.75).sin().powf(0.8)).max(0.03)
    } else {
        let t = (v - 0.75) / 0.25;
        half * (1.0 - 0.35 * t * t).sqrt()
    }
}

/// The kite's front at `(x, y)`, hung: curved forward at its middle.
fn kite_front(x: f64) -> f64 {
    let [half, _, thick, radius] = KITE;
    let crown = radius - (radius * radius - half * half).sqrt();
    SHIELD_OFF + thick + crown - (radius - (radius * radius - x * x).sqrt())
}

/// The kite's grid: rows from its top down, `columns` across.
fn kite_grid(rows: u32, columns: u32) -> Vec<[f64; 3]> {
    let length = KITE[1];
    let mut points = Vec::new();
    for row in 0..rows {
        let v = 1.0 - f64::from(row) / f64::from(rows - 1);
        let half = kite_half(v);
        for column in 0..columns {
            let x = -half + 2.0 * half * f64::from(column) / f64::from(columns - 1);
            points.push([x, length * v + SHIELD_RIM, kite_front(x)]);
        }
    }
    points
}

/// Points that bound the shield as hung, rim and all: what its footprint and its lean are
/// worked out from.
fn shield_points(kite: bool) -> Vec<DVec3> {
    let mut points = Vec::new();
    let add_ball = |points: &mut Vec<DVec3>, p: DVec3, r: f64| {
        for d in [DVec3::X, DVec3::Y, DVec3::Z] {
            points.push(p + d * r);
            points.push(p - d * r);
        }
    };
    if kite {
        let (rows, columns) = (14, 9);
        let grid = kite_grid(rows, columns);
        for p in &grid {
            let p = DVec3::from_array(*p);
            add_ball(&mut points, p - DVec3::Z * KITE[2] * 0.5, SHIELD_RIM);
        }
    } else {
        let centre = ROUND_R + SHIELD_RIM;
        for k in 0..32 {
            let a = TAU * f64::from(k) / 32.0;
            let dir = DVec3::new(a.cos(), a.sin(), 0.0);
            for [r, z] in DISH.iter().chain(BOSS.iter()) {
                points.push(DVec3::new(0.0, centre, SHIELD_OFF + z) + dir * *r);
            }
            add_ball(
                &mut points,
                DVec3::new(0.0, centre, SHIELD_OFF + 0.008) + dir * ROUND_R,
                SHIELD_RIM,
            );
        }
    }
    // The strap behind.
    for y in [0.2, 0.55] {
        points.push(DVec3::new(0.0, y, 0.0));
    }
    points
}

/// The shield's pose for its rest and its footprint there.
fn shield_frame(ask: &Ask<'_>) -> (Pose, [f64; 3]) {
    let kite = ask.choice("form") == "kite";
    let points = shield_points(kite);
    let half = points.iter().map(|p| p.x.abs()).fold(0.0, f64::max);
    let turn = if ask.state("rest") == "lean" {
        DQuat::from_rotation_x(-SHIELD_TILT)
    } else {
        DQuat::IDENTITY
    };
    let turned: Vec<DVec3> = points.iter().map(|p| turn * *p).collect();
    let lo = turned
        .iter()
        .fold(DVec3::splat(f64::INFINITY), |a, p| a.min(*p));
    let hi = turned
        .iter()
        .fold(DVec3::splat(f64::NEG_INFINITY), |a, p| a.max(*p));
    let pose = Pose::at([0.0, -lo.y, -lo.z]).rotated(turn);
    (pose, [2.0 * half, hi.y - lo.y, hi.z - lo.z])
}

/// `keep:shield`: a round boarded shield with an iron boss, or a kite curved about its
/// length; an iron rim, a painted face and a strap behind to hang it by.
fn shield() -> Made {
    Made {
        id: "keep:shield",
        kind: "shield",
        class: ThingClass::furniture(),
        params: SHIELD_PARAMS,
        states: SHIELD_STATES,
        variants: 4,
        tags: &[],
        size: |ask| shield_frame(ask).1,
        build: shield_build,
        hook: Some(|ask| {
            let (pose, _) = shield_frame(ask);
            pose.transform_point(DVec3::new(0.0, 0.52, SHIELD_OFF * 0.5))
                .to_array()
        }),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn shield_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let kite = ask.choice("form") == "kite";
    let (pose, _) = shield_frame(ask);
    let n = ask.segs(32);
    let rim_n = if ask.merged { 4 } else { 8 };
    let mut built = Built::default();
    let face_up = DQuat::from_rotation_x(FRAC_PI_2);
    let strap = rounded(
        [-0.026, 0.2, 0.004],
        [0.026, 0.55, SHIELD_OFF + 0.002],
        0.004,
        1,
    );
    if kite {
        let (rows, columns) = if ask.merged { (10, 6) } else { (14, 9) };
        let grid = kite_grid(rows, columns);
        let sheet = Geometry::grid(grid.clone(), columns, ashlar::GridBack::Thickness(KITE[2]));
        let c = columns as usize;
        let mut border: Vec<[f64; 3]> = grid[..c].to_vec();
        border.extend((1..rows as usize).map(|r| grid[r * c + c - 1]));
        // The point is two corners, not the bottom row's every point: the rim's wire is
        // thicker than the point is wide between them.
        border.push(grid[(rows as usize - 1) * c]);
        border.extend((1..rows as usize - 1).rev().map(|r| grid[r * c]));
        let border: Vec<[f64; 3]> = border
            .into_iter()
            .map(|p| [p[0], p[1], p[2] - KITE[2] * 0.5])
            .collect();
        let rim = Geometry::sweep_curve_closed(
            Profile2D::circle(SHIELD_RIM, rim_n),
            Spine3D::polyline(border),
        );
        built
            .fine
            .push(boxed("face", moved(sheet, pose), "painted"));
        built.fine.push(swept("rim", moved(rim, pose), "iron"));
        built.middle.push(boxed(
            "face-light",
            moved(
                Geometry::grid(kite_grid(5, 3), 3, ashlar::GridBack::Thickness(KITE[2])),
                pose,
            ),
            "painted",
        ));
        built.coarse.push(boxed(
            "shield-far",
            moved(
                cube([-0.2, 0.25, SHIELD_OFF], [0.2, KITE[1], SHIELD_OFF + 0.03]),
                pose,
            ),
            "painted",
        ));
    } else {
        let centre = Pose::at([0.0, ROUND_R + SHIELD_RIM, SHIELD_OFF]).rotated(face_up);
        let board = Geometry::revolve(DISH.to_vec(), n).placed(centre);
        let boss = Geometry::revolve(BOSS.to_vec(), n).placed(centre);
        let rim_points: Vec<[f64; 3]> = (0..n)
            .map(|k| {
                let a = TAU * f64::from(k) / f64::from(n);
                [
                    ROUND_R * a.cos(),
                    ROUND_R + SHIELD_RIM + ROUND_R * a.sin(),
                    SHIELD_OFF + 0.008,
                ]
            })
            .collect();
        let rim = Geometry::sweep_curve_closed(
            Profile2D::circle(SHIELD_RIM, rim_n),
            Spine3D::polyline(rim_points),
        );
        built
            .fine
            .push(boxed("face", moved(board, pose), "painted"));
        built
            .fine
            .push(Element::new("boss", moved(boss, pose), "iron"));
        built.fine.push(swept("rim", moved(rim, pose), "iron"));
        built.middle.push(boxed(
            "face-light",
            moved(
                Geometry::revolve(
                    vec![
                        [0.0, 0.0],
                        [ROUND_R + 0.004, 0.0],
                        [ROUND_R, 0.014],
                        [0.0, 0.06],
                    ],
                    10,
                )
                .placed(centre),
                pose,
            ),
            "painted",
        ));
        built.coarse.push(boxed(
            "shield-far",
            moved(
                Geometry::cylinder(ROUND_R, 0.03, 8)
                    .placed(Pose::at([0.0, ROUND_R + SHIELD_RIM, SHIELD_OFF]).rotated(face_up)),
                pose,
            ),
            "painted",
        ));
    }
    built
        .fine
        .push(boxed("strap", moved(strap, pose), "furniture"));
    Ok(built)
}

// ------------------------------------------------------------------ brazier

/// The brazier bowl's outside, then its inside, `[r, y]`.
const BOWL: [[f64; 2]; 14] = [
    [0.0, 0.77],
    [0.09, 0.772],
    [0.17, 0.795],
    [0.235, 0.845],
    [0.27, 0.91],
    [0.278, 0.94],
    [0.276, 0.952],
    [0.268, 0.956],
    [0.26, 0.948],
    [0.255, 0.93],
    [0.228, 0.855],
    [0.165, 0.81],
    [0.088, 0.788],
    [0.0, 0.785],
];

/// The bowl's inside at height `y`, from the inner half of [`BOWL`].
fn bowl_inside(y: f64) -> f64 {
    let inner = &BOWL[9..];
    for pair in inner.windows(2) {
        let ([ra, ya], [rb, yb]) = (pair[0], pair[1]);
        if (y - ya) * (y - yb) <= 0.0 {
            return ra + (rb - ra) * (y - ya) / (yb - ya);
        }
    }
    0.0
}

/// `keep:brazier`: a hammered iron bowl with a rolled rim on a tripod of scrolled legs tied
/// by a ring, a bed of coals in it. The fixtures light it as a hearth by night.
fn brazier() -> Made {
    Made {
        id: "keep:brazier",
        kind: "brazier",
        class: ThingClass::furniture(),
        params: ONLY_DETAIL,
        states: NO_STATES,
        variants: 2,
        tags: &["light"],
        size: |_| [0.556, 0.97, 0.556],
        build: brazier_build,
        hook: None,
    }
}

fn brazier_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let cz = 0.278;
    let n = ask.segs(32);
    let wire = if ask.merged { 5 } else { 8 };
    let mut built = Built::default();
    built.fine.push(
        round(
            "bowl",
            turned(BOWL.to_vec(), n, [0.0, 0.0, cz]),
            "cast_iron",
        )
        .collision(Collision::Hull),
    );
    let bed = 0.875;
    built.fine.push(round(
        "ash",
        turned(
            vec![
                [0.0, 0.79],
                [bowl_inside(0.8) + 0.002, 0.8],
                [bowl_inside(0.84) + 0.002, 0.84],
                [bowl_inside(bed) + 0.002, bed],
                [0.0, bed + 0.004],
            ],
            n,
            [0.0, 0.0, cz],
        ),
        "coals",
    ));
    let mut rng = ask.stream("brazier");
    let turn = rng.range(0.0, TAU);
    let lumps = moved(
        crate::household::coal_lumps([0.0, bed + 0.004, 0.0], [0.36, 0.36]),
        Pose::at([0.0, 0.0, cz]).rotated(DQuat::from_rotation_y(turn)),
    );
    built.fine.push(boxed("coals", lumps, "coals"));
    let mut legs = Vec::new();
    for k in 0..3 {
        let a = TAU * f64::from(k) / 3.0 + FRAC_PI_2;
        let at = |r: f64, y: f64| [r * a.cos(), y, cz + r * a.sin()];
        legs.push(bent(
            &[
                at(0.1, 0.8),
                at(0.15, 0.62),
                at(0.22, 0.1),
                at(0.235, 0.035),
                at(0.2, 0.016),
                at(0.17, 0.05),
            ],
            0.022,
            0.015,
            wire,
        )?);
    }
    legs.push(torus(
        [0.0, 0.35, cz],
        [0.0, 1.0, 0.0],
        0.186,
        0.01,
        [ask.segs(24), wire.min(6)],
    ));
    built
        .fine
        .push(swept("legs", join(legs), "cast_iron").collision(Collision::Hull));
    built.middle.push(round(
        "brazier-light",
        join([
            turned(
                vec![
                    [0.0, 0.77],
                    [0.2, 0.8],
                    [0.278, 0.94],
                    [0.26, 0.955],
                    [0.0, 0.88],
                ],
                12,
                [0.0, 0.0, cz],
            ),
            post([0.0, 0.0, cz + 0.22], [0.0, 0.8, cz + 0.12], 0.012, 5),
            post([-0.19, 0.0, cz - 0.11], [-0.09, 0.8, cz - 0.05], 0.012, 5),
            post([0.19, 0.0, cz - 0.11], [0.09, 0.8, cz - 0.05], 0.012, 5),
        ]),
        "cast_iron",
    ));
    built.coarse.push(round(
        "brazier-far",
        join([
            Geometry::cylinder(0.27, 0.18, 8).placed(Pose::at([0.0, 0.77, cz])),
            Geometry::cylinder(0.12, 0.77, 6).placed(Pose::at([0.0, 0.0, cz])),
        ]),
        "cast_iron",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ torch sconce

/// How far a sconce's torch leans out from the wall, radians from upright.
const TORCH_LEAN: f64 = 0.3;
/// Where the torch's foot is, `[y, z]`, and its handle's length.
const TORCH_FOOT: [f64; 2] = [0.0062, 0.055];
const TORCH_HANDLE: f64 = 0.55;

/// The point `s` metres up the torch's axis.
fn torch_at(s: f64) -> DVec3 {
    DVec3::new(0.0, TORCH_FOOT[0], TORCH_FOOT[1]) + torch_axis() * s
}

fn torch_axis() -> DVec3 {
    DVec3::new(0.0, TORCH_LEAN.cos(), TORCH_LEAN.sin())
}

/// The torch head's stations: how far up the axis, and the radius of each corner of a
/// jittered polygon of cloth, drawn from the head's stream.
fn torch_head(ask: &Ask<'_>) -> Vec<(f64, Vec<f64>)> {
    let mut rng = ask.stream("torch-head");
    let sides = 9;
    [
        (0.47, 0.03),
        (0.51, 0.04),
        (0.56, 0.043),
        (0.6, 0.036),
        (0.63, 0.018),
    ]
    .iter()
    .map(|(s, r)| {
        (
            *s,
            (0..sides)
                .map(|_| r * (1.0 + rng.range(-0.1, 0.06)))
                .collect(),
        )
    })
    .collect()
}

/// The torch head's corners in the thing's frame, station by station.
fn torch_head_points(ask: &Ask<'_>) -> Vec<Vec<DVec3>> {
    let axis = torch_axis();
    let side = DVec3::X;
    let up = axis.cross(side);
    torch_head(ask)
        .into_iter()
        .map(|(s, radii)| {
            #[allow(clippy::cast_precision_loss, reason = "nine corners")]
            let count = radii.len() as f64;
            radii
                .iter()
                .enumerate()
                .map(|(k, r)| {
                    #[allow(clippy::cast_precision_loss, reason = "nine corners")]
                    let a = TAU * k as f64 / count;
                    torch_at(s) + (side * a.cos() + up * a.sin()) * *r
                })
                .collect()
        })
        .collect()
}

/// `keep:torch-sconce`: an iron backplate nailed to the wall, two arms with rings holding a
/// torch leaning out, its head of pitched cloth. The fixtures light it by night.
fn torch_sconce() -> Made {
    Made {
        id: "keep:torch-sconce",
        kind: "torch",
        class: ThingClass::small(),
        params: ONLY_DETAIL,
        states: NO_STATES,
        variants: 2,
        tags: &["light"],
        size: |ask| {
            let head = torch_head_points(ask);
            let top = head.iter().flatten().map(|p| p.y).fold(0.0, f64::max);
            let out = head.iter().flatten().map(|p| p.z).fold(0.0, f64::max);
            [0.1, top, out]
        },
        build: torch_build,
        hook: None,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn torch_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let wire = if ask.merged { 4 } else { 5 };
    let mut built = Built::default();
    let mut iron = vec![rounded(
        [-0.05, 0.04, 0.0],
        [0.05, 0.24, 0.012],
        0.008,
        if ask.merged { 1 } else { 2 },
    )];
    if !ask.merged {
        for y in [0.065, 0.215] {
            iron.push(shapes::nail([0.0, y, 0.012], [0.0, 0.0, 1.0], 0.006));
        }
    }
    let axis = torch_axis();
    for (s, r) in [(0.07, 0.024), (0.24, 0.028)] {
        let c = torch_at(s);
        iron.push(torus(
            c.to_array(),
            axis.to_array(),
            r,
            0.0045,
            [if ask.merged { 8 } else { 10 }, wire],
        ));
        let back = c - DVec3::Z * (r + 0.002) / TORCH_LEAN.cos();
        iron.push(bent(
            &[
                [0.0, c.y - 0.03, 0.01],
                [0.0, c.y - 0.03, back.z - 0.02],
                [0.0, back.y, back.z],
            ],
            0.01,
            0.005,
            wire,
        )?);
    }
    built.fine.push(boxed("sconce", join(iron), "cast_iron"));
    built.fine.push(swept(
        "handle",
        Geometry::sweep_tapered(
            circle(0.02, ask.segs(10)),
            [torch_at(0.0).to_array(), torch_at(TORCH_HANDLE).to_array()],
            1.3,
            0.0,
        ),
        "furniture_inner",
    ));
    let head = torch_head_points(ask);
    let stations: Vec<LoftStation> = torch_head(ask)
        .into_iter()
        .zip(&head)
        .map(|((s, _), corners)| {
            let centre = torch_at(s);
            let (side, up) = (DVec3::X, axis.cross(DVec3::X));
            let outline: Vec<[f64; 2]> = corners
                .iter()
                .map(|p| {
                    let d = *p - centre;
                    [d.dot(side), d.dot(up)]
                })
                .collect();
            LoftStation::frame(
                centre.to_array(),
                axis.to_array(),
                up.to_array(),
                Profile2D::polygon(outline),
            )
        })
        .collect();
    built
        .fine
        .push(boxed("head", Geometry::loft(stations), "pitch"));
    built.middle.push(boxed(
        "sconce-light",
        join([
            cube([-0.05, 0.04, 0.0], [0.05, 0.24, 0.012]),
            post([0.0, 0.2, 0.006], torch_at(0.24).to_array(), 0.006, 4),
        ]),
        "cast_iron",
    ));
    built.middle.push(round(
        "torch-light",
        post(
            torch_at(0.0).to_array(),
            torch_at(0.47).to_array(),
            0.022,
            5,
        ),
        "furniture_inner",
    ));
    built.middle.push(round(
        "head-light",
        post(
            torch_at(0.47).to_array(),
            torch_at(0.62).to_array(),
            0.04,
            5,
        ),
        "pitch",
    ));
    built.coarse.push(boxed(
        "torch-far",
        post(torch_at(0.0).to_array(), torch_at(0.6).to_array(), 0.03, 4),
        "pitch",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ chain

const CHAIN_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "span",
        range: ParamRange::Float([0.6, 1.0]),
        doc: "between the wall rings, metres",
    },
    ParamSpec {
        name: "sag",
        range: ParamRange::Float([0.10, 0.25]),
        doc: "how far the chain hangs below its rings, metres",
    },
    DETAIL,
];

/// How far in front of the wall the chain hangs.
const CHAIN_Z: f64 = 0.045;
/// A wall ring's radius and wire.
const CHAIN_RING: [f64; 2] = [0.035, 0.007];

/// Where the chain's ends hang: half its span, and the height of its ends.
fn chain_ends(ask: &Ask<'_>) -> (f64, f64, f64) {
    let span = ask.float("span").clamp(0.6, 1.0);
    let sag = ask.float("sag").clamp(0.1, 0.25);
    (span * 0.5, sag + 0.026, sag)
}

/// The catenary a chain of `span` and `sag` hangs on, in its own frame.
pub fn chain_path(span: f64, sag: f64) -> Spine3D {
    let y = sag + 0.026;
    Spine3D::catenary([-span * 0.5, y, CHAIN_Z], [span * 0.5, y, CHAIN_Z], sag, 24)
}

/// `keep:chain`: two rings hanging from staples in the wall, a chain of forged links
/// sagging between them.
fn chain() -> Made {
    Made {
        id: "keep:chain",
        kind: "chain",
        class: ThingClass::furniture(),
        params: CHAIN_PARAMS,
        states: NO_STATES,
        variants: 2,
        tags: &[],
        size: |ask| {
            let (half, y, _) = chain_ends(ask);
            [
                2.0 * half + 0.05,
                y + 2.0 * CHAIN_RING[0] + 0.04,
                CHAIN_Z + CHAIN_RING[0] + CHAIN_RING[1],
            ]
        },
        build: chain_build,
        hook: None,
    }
}

fn chain_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let (half, y, sag) = chain_ends(ask);
    let path = chain_path(2.0 * half, sag);
    let (link, wire) = if ask.merged { (0.065, 4) } else { (0.05, 6) };
    let links = Geometry::chain_along(&path, link, 0.032, 0.006, wire)?;
    let [ring_r, ring_w] = CHAIN_RING;
    let mut iron = Vec::new();
    for side in [-1.0, 1.0] {
        let x = side * half;
        let ring_y = y + ring_r - 0.006;
        let top = ring_y + ring_r;
        iron.push(torus(
            [x, ring_y, CHAIN_Z],
            [1.0, 0.0, 0.0],
            ring_r,
            ring_w,
            [ask.segs(16), wire],
        ));
        iron.push(rounded(
            [x - 0.025, top - 0.03, 0.0],
            [x + 0.025, top + 0.04, 0.008],
            0.004,
            1,
        ));
        iron.push(bent(
            &[
                [x, top - 0.012, 0.004],
                [x, top - 0.012, CHAIN_Z],
                [x, top + 0.014, CHAIN_Z],
                [x, top + 0.014, 0.004],
            ],
            0.008,
            0.005,
            wire,
        )?);
    }
    let mut built = Built::default();
    built.fine.push(swept("links", links, "iron"));
    built.fine.push(swept("rings", join(iron), "iron"));
    let rope = |r: f64, n: u32| Geometry::sweep_curve(Profile2D::circle(r, n), path.clone());
    built
        .middle
        .push(swept("chain-light", rope(0.014, 6), "iron"));
    built.middle.push(boxed(
        "rings-light",
        join([-1.0, 1.0].map(|side: f64| {
            cube(
                [side * half - 0.025, y, 0.0],
                [
                    side * half + 0.025,
                    y + 2.0 * ring_r + 0.04,
                    CHAIN_Z + ring_r,
                ],
            )
        })),
        "iron",
    ));
    built
        .coarse
        .push(swept("chain-far", rope(0.016, 4), "iron"));
    Ok(built)
}
