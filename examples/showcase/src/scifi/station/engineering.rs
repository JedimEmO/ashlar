//! Engineering: the reactor column and the railed ring round it, the pipe
//! manifolds, the power breaker, the workbench and its tool wall, and the
//! hood that takes a generator's heat into the ceiling.
//!
//! The reactor is authored on its own axis, standing on the deck at the
//! part origin. The manifold, the breaker, the workbench and the tool wall
//! are authored in their wall's frame: the wall face at `Z = 0`, the room
//! towards `+Z`, `Y` up from the deck and centred on `X`.

#![allow(
    clippy::many_single_char_names,
    reason = "solids are laid out in x, y and z, their sizes in w, h and d, as the drawings are"
)]

use std::f64::consts::{FRAC_PI_4, TAU};

use ashlar::{
    Axis, Element, Geometry, Joint, MaterialDefinition, ParamValue, Part, Pose, Profile2D, Socket,
    SocketSurface, Spine3D, ValidationError,
};
use ashlar_things::{RunSpec, build_run, lay_run};

use super::{bevelled, boxed, circle, rod_x, rod_z, rounded, solid, tuned};

/// The reactor column's radius.
pub const REACTOR: f64 = 0.8;
/// The radius of the railed ring round it.
pub const RING: f64 = 1.6;
/// Where the glowing core runs, from and to over the deck.
pub const CORE: [f64; 2] = [1.05, 2.35];
/// The breaker's hinge, and the angle that throws it off.
pub const BREAKER: (&str, f64) = ("breaker", 1.2);
/// The workbench's top: depth and height.
pub const BENCH: [f64; 2] = [0.75, 0.9];

/// A ring of `count` boxes `size` across, standing at `radius` round the
/// axis from `y0` to `y1`.
fn bars(count: u32, radius: f64, size: f64, y: [f64; 2]) -> Geometry {
    Geometry::union_all((0..count).map(|k| {
        let a = TAU * f64::from(k) / f64::from(count);
        let turn = ashlar::glam::DQuat::from_rotation_y(-a);
        // A cuboid stands from its least corner, so the corner goes half a
        // bar back from the bar's middle at `radius`.
        let corner = ashlar::glam::DVec3::new(radius * a.cos(), y[0], radius * a.sin())
            + turn * ashlar::glam::DVec3::new(-size * 0.5, 0.0, -size * 0.5);
        Geometry::cuboid([size, y[1] - y[0], size])
            .placed(Pose::at(corner.to_array()).rotated(turn))
    }))
}

/// A flat ring of `section` round the axis at `radius` and height `y`.
fn hoop(radius: f64, y: f64, section: [f64; 2], segments: u32) -> Geometry {
    let [w, h] = [section[0] * 0.5, section[1] * 0.5];
    Geometry::sweep_closed(
        [[-w, -h], [w, -h], [w, h], [-w, h]],
        (0..segments).map(|k| {
            let a = TAU * f64::from(k) / f64::from(segments);
            [radius * a.cos(), y, radius * a.sin()]
        }),
    )
}

/// The reactor column in a room `clear` high: a casing on a plinth from
/// the deck to the ceiling, its middle open on a core that glows in bands
/// behind a cage of bars, coolant pipes out of its foot into the deck and
/// out of its head into the ceiling, and a worn hazard ring on the deck
/// round its plinth.
///
/// The casing collides as two boxes, its foot under a walker's jump and its
/// head up to the ceiling, so the column is no top to stand on.
///
/// # Errors
///
/// What the part refuses.
pub fn reactor(id: &str, clear: f64) -> Result<Part, ValidationError> {
    let r = REACTOR;
    let [c0, c1] = CORE;
    let foot = Geometry::revolve(
        vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 0.1],
            [0.86, 0.14],
            [r, 0.2],
            [r, c0 - 0.12],
            [r + 0.06, c0 - 0.1],
            [r + 0.06, c0],
            [0.0, c0],
        ],
        48,
    );
    let head = Geometry::revolve(
        vec![
            [0.0, c1],
            [r + 0.06, c1],
            [r + 0.06, c1 + 0.1],
            [r, c1 + 0.12],
            [r, clear - 0.65],
            [0.7, clear - 0.5],
            [0.56, clear - 0.35],
            [0.56, clear - 0.18],
            [0.68, clear - 0.16],
            [0.68, clear],
            [0.0, clear],
        ],
        48,
    );
    let core = Geometry::cylinder(0.6, c1 - c0 - 0.01, 32).placed(Pose::at([0.0, c0 + 0.005, 0.0]));
    let mut bands = Vec::new();
    let mut y = c0 + 0.18;
    while y < c1 - 0.1 {
        bands.push(Geometry::cylinder(0.625, 0.05, 32).placed(Pose::at([0.0, y, 0.0])));
        y += 0.28;
    }
    let cage = Geometry::union_all([
        bars(24, 0.74, 0.04, [c0, c1]),
        hoop(0.74, c0 + 0.45, [0.05, 0.03], 32),
        hoop(0.74, c1 - 0.45, [0.05, 0.03], 32),
    ]);
    let mut pipes = Vec::new();
    let mut flanges = Vec::new();
    for k in 0..4 {
        let a = FRAC_PI_4 + std::f64::consts::FRAC_PI_2 * f64::from(k);
        let (c, s) = (a.cos(), a.sin());
        let at = |radius: f64, y: f64| [radius * c, y, radius * s];
        for (from, bend, to) in [
            (at(r - 0.02, 0.6), at(1.2, 0.6), at(1.2, -0.02)),
            (
                at(r - 0.02, clear - 0.9),
                at(1.15, clear - 0.9),
                at(1.15, clear + 0.02),
            ),
        ] {
            pipes.push(Geometry::sweep_curve(
                Profile2D::circle(0.07, 14),
                Spine3D::filleted([from, bend, to], 0.16, 5)?,
            ));
        }
        for (radius, y) in [(1.2, 0.0), (1.15, clear - 0.04), (1.0, 0.6)] {
            let [x, _, z] = at(radius, y);
            let flange = if radius > 1.1 {
                Geometry::cylinder(0.11, 0.04, 16).placed(Pose::at([x, y, z]))
            } else {
                // A collar round the pipe where it leaves the casing, its
                // axis along the pipe's run out from the column.
                let out = ashlar::glam::DVec3::new(c, 0.0, s);
                Geometry::cylinder(0.1, 0.05, 16).placed(
                    Pose::at([x - c * 0.025, y, z - s * 0.025]).rotated(
                        ashlar::glam::DQuat::from_rotation_arc(ashlar::glam::DVec3::Y, out),
                    ),
                )
            };
            flanges.push(flange);
        }
    }
    let ring = Geometry::cylinder(1.5, 0.008, 48)
        .subtract(Geometry::cylinder(1.02, 0.02, 48).placed(Pose::at([0.0, -0.005, 0.0])));
    Part::builder(id)
        .element(solid("foot", foot, "reactor").interior())
        .element(solid("head", head, "reactor").interior())
        .element(Element::new("core", core, "core").interior().standalone())
        .element(Element::new("bands", Geometry::union_all(bands), "dark").interior())
        .element(Element::new("cage", cage, "rib").interior())
        .element(Element::new("coolant", Geometry::union_all(pipes), "pipe-blue").interior())
        .element(Element::new("flanges", Geometry::union_all(flanges), "rib").interior())
        .element(Element::new("ring", ring, "hazard-floor").interior())
        .build()
}

/// The railed ring round a reactor at `centre`, in the building's frame:
/// the sci-fi railing laid closed round a circle of [`RING`], no gate in it.
///
/// # Errors
///
/// What the run or the style refuses.
pub fn reactor_rail(id: &str, centre: [f64; 2]) -> Result<Part, ValidationError> {
    let corners = 16_u32;
    let spec = RunSpec {
        id: id.to_owned(),
        path: (0..corners)
            .map(|k| {
                let a = TAU * f64::from(k) / f64::from(corners);
                [centre[0] + RING * a.cos(), centre[1] + RING * a.sin()]
            })
            .collect(),
        closed: true,
        bay: [0.5, 0.9],
        openings: Vec::new(),
        seed: 7,
    };
    let run = lay_run(&spec, &|_, _| 0.0)?;
    build_run(&spec, &run, &crate::things::scifi_devices::Railing)
}

/// A pipe manifold `length` long on a wall: a plinth on the deck, a run of
/// upright pipes in blue and yellow between two headers, hand wheels, a
/// gauge and each pipe turning into the wall at its head. The pipes collide
/// as their bounds, from the plinth to under the ceiling.
///
/// # Errors
///
/// What the part refuses.
pub fn manifold(id: &str, length: f64) -> Result<Part, ValidationError> {
    let x = length * 0.5;
    let z = 0.22;
    let (low, high, top) = (0.7, 2.4, 3.2);
    let count = ((length - 0.3) / 0.45).floor().max(2.0);
    let pitch = (length - 0.3) / count;
    let (mut blue, mut yellow, mut fittings) = (Vec::new(), Vec::new(), Vec::new());
    let mut wheels = Vec::new();
    let mut k = 0;
    let mut at = -x + 0.15 + pitch * 0.5;
    while at < x - 0.15 {
        let pipe = Geometry::union_all([
            Geometry::cylinder(0.055, top - 0.15, 18).placed(Pose::at([at, 0.15, z])),
            rod_z(0.055, 0.0, z, at, top, 18),
        ]);
        if k % 2 == 0 {
            blue.push(pipe);
        } else {
            yellow.push(pipe);
        }
        for y in [low, high] {
            fittings.push(Geometry::cylinder(0.08, 0.06, 18).placed(Pose::at([at, y - 0.03, z])));
        }
        if k % 3 == 1 {
            let y = 1.25;
            wheels.push(Geometry::sweep_closed(
                circle(0.01, 8),
                (0..20).map(|j| {
                    let a = TAU * f64::from(j) / 20.0;
                    [at + 0.1 * a.cos(), y + 0.1 * a.sin(), z + 0.14]
                }),
            ));
            wheels.push(rod_z(0.014, z, z + 0.14, at, y, 10));
            fittings.push(bevelled(
                [at - 0.075, y - 0.075, z - 0.075],
                [at + 0.075, y + 0.075, z + 0.075],
                0.015,
            ));
        }
        k += 1;
        at += pitch;
    }
    let headers =
        Geometry::union_all([low, high].map(|y| rod_x(0.085, -x + 0.05, x - 0.05, y, z, 20)));
    let gauge = Geometry::cylinder(0.075, 0.03, 20).placed(
        Pose::at([-x + 0.15 + pitch, 1.7, z + 0.07]).rotated(ashlar::glam::DQuat::from_rotation_x(
            std::f64::consts::FRAC_PI_2,
        )),
    );
    let face = Geometry::cylinder(0.062, 0.006, 20).placed(
        Pose::at([-x + 0.15 + pitch, 1.7, z + 0.1]).rotated(ashlar::glam::DQuat::from_rotation_x(
            std::f64::consts::FRAC_PI_2,
        )),
    );
    let mut part = Part::builder(id)
        .element(
            solid(
                "plinth",
                bevelled([-x, 0.0, 0.0], [x, 0.15, 0.42], 0.01),
                "hazard",
            )
            .interior(),
        )
        .element(Element::new("headers", headers, "rib").interior())
        .element(Element::new("fittings", Geometry::union_all(fittings), "rib").interior())
        .element(Element::new("gauge", gauge, "rib").interior())
        .element(
            Element::new("gauge-face", face, "screen")
                .interior()
                .standalone(),
        );
    for (name, pipes, slot) in [
        ("blue", blue, "pipe-blue"),
        ("yellow", yellow, "pipe-yellow"),
    ] {
        if !pipes.is_empty() {
            part = part.element(
                solid(&format!("pipes-{name}"), Geometry::union_all(pipes), slot).interior(),
            );
        }
    }
    if !wheels.is_empty() {
        part =
            part.element(Element::new("wheels", Geometry::union_all(wheels), "valve").interior());
    }
    part.build()
}

/// The works' power breaker on a wall: a cabinet with a hazard surround, a
/// green and a red lamp, and a heavy lever on its hinge [`BREAKER`]. At zero
/// the lever stands up and the power is on; thrown to the limit it swings
/// out and down, and the power is off.
///
/// # Errors
///
/// What the part refuses.
pub fn breaker(id: &str) -> Result<Part, ValidationError> {
    let (name, limit) = BREAKER;
    let pivot = [0.0, 1.42, 0.22];
    let lever = Geometry::union_all([
        boxed([-0.022, 1.42, 0.2], [0.022, 1.76, 0.24]),
        rod_x(0.05, -0.04, 0.04, pivot[1], pivot[2], 16),
    ]);
    let handle = rod_x(0.026, -0.09, 0.09, 1.76, 0.22, 14);
    Part::builder(id)
        .element(
            solid(
                "cabinet",
                bevelled([-0.3, 1.0, 0.0], [0.3, 1.9, 0.18], 0.012)
                    .subtract(boxed([-0.26, 1.04, 0.175], [0.26, 1.86, 0.19]).cut_material("dark")),
                "door",
            )
            .interior(),
        )
        .element(
            Element::new(
                "surround",
                Geometry::union_all([
                    boxed([-0.34, 0.96, 0.0], [-0.3, 1.94, 0.012]),
                    boxed([0.3, 0.96, 0.0], [0.34, 1.94, 0.012]),
                    boxed([-0.3, 0.96, 0.0], [0.3, 1.0, 0.012]),
                    boxed([-0.3, 1.9, 0.0], [0.3, 1.94, 0.012]),
                ]),
                "hazard",
            )
            .interior(),
        )
        .element(
            Element::new(
                "mount",
                bevelled([-0.07, 1.34, 0.17], [0.07, 1.5, 0.2], 0.008),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "lamp-on",
                rounded([-0.2, 1.74, 0.175], [-0.14, 1.8, 0.2], 0.006),
                "lamp-green",
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "lamp-off",
                rounded([0.14, 1.74, 0.175], [0.2, 1.8, 0.2], 0.006),
                "lamp-red",
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new("lever", lever, "rib")
                .interior()
                .on_joint(name),
        )
        .element(
            Element::new("handle", handle, "valve")
                .interior()
                .on_joint(name),
        )
        .joint(Joint::hinge(name, Pose::at(pivot), Axis::X, [0.0, limit]))
        .build()
}

/// A workbench `length` long on a wall: a steel top [`BENCH`] on a frame
/// with a shelf under it, a bank of drawers at its right end and a vice at
/// its left. Things stand on its `top`, which keeps clear of the vice.
///
/// # Errors
///
/// What the part refuses.
pub fn workbench(id: &str, length: f64) -> Result<Part, ValidationError> {
    let x = length * 0.5;
    let [d, y] = BENCH;
    let mut frame = vec![
        bevelled([-x, y - 0.05, 0.0], [x, y, d], 0.008),
        boxed([-x + 0.04, 0.16, 0.04], [x - 0.04, 0.19, d - 0.04]),
    ];
    for lx in [-x + 0.03, x - 0.09] {
        for lz in [0.03, d - 0.09] {
            frame.push(boxed([lx, 0.0, lz], [lx + 0.06, y - 0.05, lz + 0.06]));
        }
    }
    let drawers = (x - 0.62, x - 0.1);
    let mut fronts = Vec::new();
    let mut pulls = Vec::new();
    for k in 0..3 {
        let (a, b) = (0.22 + 0.21 * f64::from(k), 0.42 + 0.21 * f64::from(k));
        fronts.push(bevelled(
            [drawers.0, a, d - 0.04],
            [drawers.1, b, d - 0.015],
            0.004,
        ));
        let m = f64::midpoint(drawers.0, drawers.1);
        pulls.push(boxed(
            [m - 0.08, b - 0.06, d - 0.015],
            [m + 0.08, b - 0.04, d],
        ));
    }
    let vice = Geometry::union_all([
        boxed([-x + 0.06, y, d - 0.2], [-x + 0.24, y + 0.06, d - 0.05]),
        boxed(
            [-x + 0.08, y + 0.06, d - 0.08],
            [-x + 0.22, y + 0.15, d - 0.05],
        ),
        boxed(
            [-x + 0.08, y + 0.06, d - 0.02],
            [-x + 0.22, y + 0.15, d + 0.01],
        ),
        rod_z(0.012, d - 0.08, d + 0.12, -x + 0.15, y + 0.09, 10),
        rod_x(0.008, -x + 0.09, -x + 0.21, y + 0.09, d + 0.12, 8),
    ]);
    let left = -x + 0.3;
    let right = x - 0.04;
    Part::builder(id)
        .element(solid("frame", Geometry::union_all(frame), "desk").interior())
        .element(
            Element::new(
                "carcass",
                bevelled(
                    [drawers.0 - 0.02, 0.19, 0.04],
                    [drawers.1 + 0.02, y - 0.05, d - 0.04],
                    0.006,
                ),
                "door",
            )
            .interior(),
        )
        .element(Element::new("drawers", Geometry::union_all(fronts), "door").interior())
        .element(Element::new("pulls", Geometry::union_all(pulls), "rib").interior())
        .element(Element::new("vice", vice, "rib").interior())
        .socket(Socket::surface(
            "top",
            Pose::at([f64::midpoint(left, right), y, d * 0.5]),
            SocketSurface::new([right - left, d - 0.08]).clear(0.5),
        ))
        .build()
}

/// The height of a tool wall's two rows of pegs.
pub const PEG_ROWS: [f64; 2] = [1.82, 1.46];

/// A tool wall `length` long: a perforated board in a frame over a bench,
/// with two rows of pegs every `pitch` along it. Each peg is a hook socket
/// `peg-{k}` at its tip, the top row first.
///
/// # Errors
///
/// What the part refuses.
pub fn tool_wall(id: &str, length: f64, pitch: f64) -> Result<Part, ValidationError> {
    let x = length * 0.5;
    let (y0, y1) = (1.08, 2.02);
    let mut part = Part::builder(id)
        .element(
            Element::new(
                "board",
                boxed([-x + 0.03, y0 + 0.03, 0.0], [x - 0.03, y1 - 0.03, 0.012]),
                "tray",
            )
            .interior(),
        )
        .element(
            Element::new(
                "board-frame",
                Geometry::union_all([
                    boxed([-x, y0, 0.0], [x, y0 + 0.03, 0.025]),
                    boxed([-x, y1 - 0.03, 0.0], [x, y1, 0.025]),
                    boxed([-x, y0, 0.0], [-x + 0.03, y1, 0.025]),
                    boxed([x - 0.03, y0, 0.0], [x, y1, 0.025]),
                ]),
                "rib",
            )
            .interior(),
        );
    let count = ((length - 0.2) / pitch).floor().max(1.0);
    let span = pitch * (count - 1.0);
    let mut pegs = Vec::new();
    let mut k = 0;
    for y in PEG_ROWS {
        let mut at = -span * 0.5;
        while at <= span * 0.5 + 1e-9 {
            pegs.push(rod_z(0.006, 0.012, 0.075, at, y, 8));
            pegs.push(Geometry::sweep(
                circle(0.006, 8),
                [[at, y - 0.004, 0.075], [at, y + 0.025, 0.088]],
            ));
            part = part.socket(Socket::new(
                format!("peg-{k}"),
                Pose::at([at, y + 0.015, 0.075]),
            ));
            k += 1;
            at += pitch;
        }
    }
    part.element(Element::new("pegs", Geometry::union_all(pegs), "rib").interior())
        .build()
}

/// A hood over a generator: a canopy from 2.5 m up narrowing into a square
/// duct to the ceiling of a room `clear` high, centred on the part origin
/// on the deck. The canopy collides as its bounds, so the generator under
/// it is no top to stand on.
///
/// # Errors
///
/// What the part refuses.
pub fn exhaust_hood(id: &str, clear: f64) -> Result<Part, ValidationError> {
    let canopy = Geometry::loft([
        ashlar::LoftStation::frame(
            [0.0, 2.5, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            Profile2D::centered_rect([1.2, 1.2]),
        ),
        ashlar::LoftStation::frame(
            [0.0, 2.62, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            Profile2D::centered_rect([1.2, 1.2]),
        ),
        ashlar::LoftStation::frame(
            [0.0, 2.95, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            Profile2D::centered_rect([0.44, 0.44]),
        ),
    ]);
    Part::builder(id)
        .element(solid("canopy", canopy, "door").interior())
        .element(
            Element::new(
                "duct",
                bevelled([-0.22, 2.95, -0.22], [0.22, clear, 0.22], 0.01),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "filter",
                boxed([-0.56, 2.49, -0.56], [0.56, 2.5, 0.56]),
                "dark",
            )
            .interior(),
        )
        .build()
}

/// The slots this module's pieces wear beyond the kit's [`PALETTE`] and the
/// sci-fi things' bindings, and the key each one wears.
///
/// [`PALETTE`]: super::PALETTE
pub const SLOTS: [(&str, &str); 2] = [
    ("reactor", "station:reactor"),
    ("core", "station:core-glow"),
];

/// The pieces of [`pieces`] that wear the kit's palette alone.
///
/// # Errors
///
/// The first piece that does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(super::hydro::on_palette(pieces()?))
}

/// A steel beam across a ceiling, `span` long along `Z` and `depth` deep:
/// an I-section from its top at the part origin, with a plate where each end
/// meets its wall. Overhead, so it does not collide.
///
/// # Errors
///
/// What the part refuses.
pub fn ceiling_beam(id: &str, span: f64, depth: f64) -> Result<Part, ValidationError> {
    let z = span * 0.5;
    let section = Geometry::union_all([
        boxed([-0.1, -0.022, -z], [0.1, 0.0, z]),
        boxed([-0.008, -depth + 0.022, -z], [0.008, -0.022, z]),
        boxed([-0.1, -depth, -z], [0.1, -depth + 0.022, z]),
    ]);
    let plates = Geometry::union_all(
        [-z, z - 0.015]
            .map(|at| bevelled([-0.16, -depth - 0.08, at], [0.16, 0.0, at + 0.015], 0.004)),
    );
    Part::builder(id)
        .element(Element::new("beam", section, "rib").interior())
        .element(Element::new("plates", plates, "rib").interior())
        .build()
}

/// One of each piece, at the works' sizes.
///
/// # Errors
///
/// The first piece that does not validate.
pub fn pieces() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        reactor("station:reactor", 3.6)?,
        reactor_rail("station:reactor-rail", [0.0, 0.0])?,
        manifold("station:manifold", 3.0)?,
        breaker("station:breaker")?,
        workbench("station:workbench", 2.2)?,
        tool_wall("station:tool-wall", 2.0, 0.24)?,
        exhaust_hood("station:hood", 3.6)?,
        ceiling_beam("station:beam", 7.925, 0.3)?,
    ])
}

/// The works' own paint: the teal band, the industrial panels, the
/// reactor's casing, its core's blue-white glow and the works' deck plate.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    use ParamValue::{Color, Float};
    let mut core = super::base().materials["library:emissive-strip"].clone();
    core.base_color = [0.4, 0.72, 1.0];
    core.emissive = [0.9, 2.4, 4.0];
    vec![
        (
            "station:band-works".to_owned(),
            tuned(
                "library:hazard-paint",
                &[
                    ("color_a", Color([0.05, 0.40, 0.40])),
                    ("stripes", Float(0.0)),
                    ("wear", Float(0.5)),
                ],
            ),
        ),
        (
            "station:panel-works".to_owned(),
            tuned(
                "library:station-panel",
                &[
                    ("color", Color([0.40, 0.42, 0.41])),
                    ("accent", Color([0.06, 0.28, 0.28])),
                    ("grime", Float(0.95)),
                    ("wear", Float(0.6)),
                ],
            ),
        ),
        (
            "station:reactor".to_owned(),
            tuned(
                "library:painted-metal",
                &[("color", Color([0.56, 0.53, 0.44])), ("wear", Float(0.45))],
            ),
        ),
        ("station:core-glow".to_owned(), core),
        (
            "station:deck-works".to_owned(),
            tuned("library:tread-plate", &[("rust", Float(0.35))]),
        ),
    ]
}
