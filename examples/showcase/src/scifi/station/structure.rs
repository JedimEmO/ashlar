//! The corridor's structure: ribs, chamfered light bays, cable trays, pipe
//! runs, the handrail, the deck grating, vent grilles, the section band and
//! the light fittings: strips, panels, glows, guides and a reading lamp.
//!
//! A rib spans a corridor and is authored across it, its middle at the part
//! origin on the deck and its width along `Z`. Everything else hangs on one
//! wall and is authored in that wall's frame: the wall face at `Z = 0`, the
//! room towards `+Z`, `Y` up from the deck and the run along `X`. A piece on
//! the far wall is the same part turned half a turn about `Y`.

use std::f64::consts::FRAC_PI_4;

use ashlar::{
    Element, Geometry, MaterialDefinition, ParamValue, Part, Pose, Profile2D, Spine3D,
    ValidationError,
};
use glam::DQuat;

use super::{along_x, bevelled, boxed, circle, rod_x, rod_z, rounded, solid, tuned};

/// How far a rib's pilaster stands off its wall.
pub const PILASTER: f64 = 0.12;
/// A rib's width along the corridor.
pub const RIB: f64 = 0.25;
/// How deep a rib's ceiling beam hangs.
pub const BEAM: f64 = 0.18;
/// The leg of a rib's 45-degree knee.
pub const KNEE: f64 = 0.35;
/// The leg of the chamfer panel in the corner between wall and ceiling.
pub const CHAMFER: f64 = 0.45;
/// The top of a cable tray, above the deck.
pub const TRAY_TOP: f64 = 2.30;
/// How far a tray reaches off its wall.
pub const TRAY_REACH: f64 = 0.30;
/// The middle of a pipe run off its wall, clear of the pilasters.
pub const PIPE_OUT: f64 = 0.18;
/// The handrail's height and how far its bar stands off the wall.
pub const RAIL: [f64; 2] = [0.95, 0.21];
/// The section band's foot and head.
pub const BAND: [f64; 2] = [1.45, 1.55];
/// How long a strip light's lens is.
pub const STRIP: f64 = 1.5;
/// How high a kick plate stands up its wall: under the 5 cm a piece must
/// rise to count as furniture standing against a wall, so a room's measure
/// of how full its walls are sees through it.
pub const KICK: f64 = 0.048;

/// A rib across a corridor `2 * half` wide between its wall faces and
/// `height` clear: a pilaster up each wall, a beam under the ceiling and a
/// 45-degree knee in each upper corner, with a foot plate at each wall.
///
/// The pilasters collide as their bounds; the crown is overhead and does not.
///
/// # Errors
///
/// What the part refuses.
pub fn rib(id: &str, half: f64, height: f64) -> Result<Part, ValidationError> {
    let w = half;
    let h = height;
    let spring = h - BEAM - KNEE;
    let crown = vec![
        [-w, spring],
        [-w + PILASTER, spring],
        [-w + PILASTER + KNEE, h - BEAM],
        [w - PILASTER - KNEE, h - BEAM],
        [w - PILASTER, spring],
        [w, spring],
        [w, h],
        [-w, h],
    ];
    let r = RIB * 0.5;
    let mut part =
        Part::builder(id).element(Element::new("crown", along_x(crown, -r, r), "rib").interior());
    for (side, z, foot) in [
        ("north", w - PILASTER, [w - PILASTER - 0.04, w]),
        ("south", -w, [-w, -w + PILASTER + 0.04]),
    ] {
        part = part
            .element(
                solid(
                    &format!("pilaster-{side}"),
                    bevelled([-r, 0.0, z], [r, spring, z + PILASTER], 0.012),
                    "rib",
                )
                .interior(),
            )
            .element(
                Element::new(
                    format!("foot-{side}"),
                    boxed([-r - 0.035, 0.0, foot[0]], [r + 0.035, 0.018, foot[1]]),
                    "rib",
                )
                .interior(),
            );
    }
    part.build()
}

/// The chamfer panel's triangle in the corner of a wall frame, `[z, y]`.
fn chamfer_profile(height: f64) -> Vec<[f64; 2]> {
    vec![[0.0, height - CHAMFER], [0.0, height], [CHAMFER, height]]
}

/// Where a strip light sits in a lit chamfer panel of a room `height` clear,
/// in the panel's own frame: its lens a centimetre inside the panel's face,
/// facing into the room and down.
pub fn strip_pose(height: f64) -> Pose {
    let half = CHAMFER * 0.5;
    let inward = std::f64::consts::FRAC_1_SQRT_2 * 0.01;
    Pose::at([0.0, height - half + inward, half - inward])
        .rotated(DQuat::from_rotation_x(-FRAC_PI_4))
}

/// A chamfer panel `length` long in the corner where a wall meets the
/// ceiling of a room `height` clear, in the wall's frame and centred on `X`.
/// A `lit` one has a recess down its middle for a strip light, lined dark.
///
/// # Errors
///
/// What the part refuses.
pub fn chamfer(id: &str, length: f64, height: f64, lit: bool) -> Result<Part, ValidationError> {
    let half = length * 0.5;
    let mut panel = along_x(chamfer_profile(height), -half, half);
    if lit {
        // The recess runs along the panel's face: across it by 0.10 m and
        // 4 cm into it, square to the face.
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let (mz, my) = (CHAMFER * 0.5, height - CHAMFER * 0.5);
        let (n, t) = ([s, -s], [s, s]);
        let corner = |along: f64, out: f64| {
            [
                mz + t[0] * along + n[0] * out,
                my + t[1] * along + n[1] * out,
            ]
        };
        let recess = vec![
            corner(-0.05, 0.03),
            corner(0.05, 0.03),
            corner(0.05, -0.04),
            corner(-0.05, -0.04),
        ];
        let lens = STRIP * 0.5 + 0.03;
        panel = panel.subtract(along_x(recess, -lens, lens).cut_material("dark"));
    }
    Part::builder(id)
        .element(Element::new("panel", panel, "ceiling").interior())
        .build()
}

/// A strip light: a lens [`STRIP`] long facing `-Y` with its housing over
/// it. The part origin is the middle of the lens's face, where the game
/// stands the light.
///
/// # Errors
///
/// What the part refuses.
pub fn light_strip(id: &str) -> Result<Part, ValidationError> {
    light_strip_of(id, STRIP)
}

/// A strip light as [`light_strip`], its lens `length` long: a short one
/// under a shelf, over a desk.
///
/// # Errors
///
/// What the part refuses.
pub fn light_strip_of(id: &str, length: f64) -> Result<Part, ValidationError> {
    let l = length * 0.5;
    Part::builder(id)
        .element(
            Element::new("lens", boxed([-l, 0.0, -0.028], [l, 0.012, 0.028]), "light")
                .interior()
                .standalone()
                .far(),
        )
        .element(
            Element::new(
                "housing",
                bevelled([-l - 0.03, 0.012, -0.04], [l + 0.03, 0.034, 0.04], 0.005),
                "rib",
            )
            .interior(),
        )
        .build()
}

/// A ceiling panel light 0.9 by 0.6 m, its lens facing `-Y` at the part
/// origin and its housing over it.
///
/// # Errors
///
/// What the part refuses.
pub fn light_panel(id: &str) -> Result<Part, ValidationError> {
    let mut part = Part::builder(id)
        .element(
            Element::new(
                "lens",
                boxed([-0.42, 0.004, -0.27], [0.42, 0.012, 0.27]),
                "light",
            )
            .interior()
            .standalone()
            .far(),
        )
        .element(
            Element::new(
                "housing",
                boxed([-0.48, 0.012, -0.33], [0.48, 0.05, 0.33]),
                "rib",
            )
            .interior(),
        );
    for (k, (min, max)) in [
        ([-0.48, 0.0, -0.33], [0.48, 0.012, -0.27]),
        ([-0.48, 0.0, 0.27], [0.48, 0.012, 0.33]),
        ([-0.48, 0.0, -0.27], [-0.42, 0.012, 0.27]),
        ([0.42, 0.0, -0.27], [0.48, 0.012, 0.27]),
    ]
    .into_iter()
    .enumerate()
    {
        part = part.element(Element::new(format!("rim-{k}"), boxed(min, max), "rib").interior());
    }
    part.build()
}

/// A screen's or a console's glow: a small lit face 0.3 by 0.2 m looking
/// along `+Z` from the part origin.
///
/// # Errors
///
/// What the part refuses.
pub fn light_glow(id: &str) -> Result<Part, ValidationError> {
    Part::builder(id)
        .element(
            Element::new(
                "face",
                boxed([-0.15, -0.1, -0.01], [0.15, 0.1, 0.0]),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// A reading lamp on a wall: a plate, a short arm and a shade with a warm
/// lens under it, in the wall's frame with its origin on the wall face. The
/// game lights it under the lens, tipped down into the room.
///
/// # Errors
///
/// What the part refuses.
pub fn light_lamp(id: &str) -> Result<Part, ValidationError> {
    Part::builder(id)
        .element(
            Element::new(
                "mount",
                Geometry::union_all([
                    bevelled([-0.04, -0.06, 0.0], [0.04, 0.06, 0.012], 0.003),
                    boxed([-0.012, -0.012, 0.012], [0.012, 0.012, 0.075]),
                ]),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "shade",
                rounded([-0.075, -0.028, 0.06], [0.075, 0.02, 0.15], 0.012),
                "tray",
            )
            .interior(),
        )
        .element(
            Element::new(
                "lens",
                boxed([-0.062, -0.033, 0.07], [0.062, -0.028, 0.14]),
                "lamp-warm",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// A night guide and emergency light: an amber lens low on a wall, in the
/// wall's frame, its origin at the lens.
///
/// # Errors
///
/// What the part refuses.
pub fn light_guide(id: &str) -> Result<Part, ValidationError> {
    Part::builder(id)
        .element(
            Element::new(
                "lens",
                boxed([-0.09, -0.012, 0.0], [0.09, 0.012, 0.014]),
                "guide",
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "bezel",
                bevelled([-0.11, -0.025, 0.0], [0.11, 0.025, 0.01], 0.003),
                "rib",
            )
            .interior(),
        )
        .build()
}

/// A cable in the tray: a polyline along the run with a few millimetres of
/// wander, resting on the tray's floor.
fn cable(length: f64, z: f64, radius: f64, seed: u32) -> Geometry {
    let half = length * 0.5;
    let wobble = |k: u32| {
        let h = (seed.wrapping_mul(2_654_435_761).wrapping_add(k * 40_503) >> 8) % 1000;
        (f64::from(h) / 1000.0 - 0.5) * 0.012
    };
    let floor = TRAY_TOP - 0.07;
    let path: Vec<[f64; 3]> = (0..=4)
        .map(|k| {
            let x = -half + length * f64::from(k) / 4.0;
            [x, floor + radius, z + wobble(k)]
        })
        .collect();
    Geometry::sweep(circle(radius, 10), path)
}

/// A cable tray `length` long on a wall, its top at [`TRAY_TOP`], reaching
/// [`TRAY_REACH`] off the wall on two brackets, with `cables` cables laid in
/// it. A `looped` tray has one more hanging out of it in a catenary under
/// the bay.
///
/// # Errors
///
/// What the part refuses.
pub fn tray(id: &str, length: f64, cables: u32, looped: bool) -> Result<Part, ValidationError> {
    let half = length * 0.5;
    let (top, floor) = (TRAY_TOP, TRAY_TOP - 0.08);
    let channel = Geometry::union_all([
        boxed([-half, floor, 0.0], [half, floor + 0.01, TRAY_REACH]),
        boxed([-half, floor, TRAY_REACH - 0.008], [half, top, TRAY_REACH]),
        boxed([-half, floor, 0.0], [half, top - 0.03, 0.008]),
    ]);
    let mut brackets = Vec::new();
    for x in [-half + 0.25, half - 0.25] {
        brackets.push(boxed(
            [x - 0.02, floor - 0.2, 0.0],
            [x + 0.02, floor, 0.006],
        ));
        brackets.push(boxed(
            [x - 0.02, floor - 0.012, 0.0],
            [x + 0.02, floor, TRAY_REACH],
        ));
        brackets.push(Geometry::sweep(
            [
                [-0.012, -0.006],
                [0.012, -0.006],
                [0.012, 0.006],
                [-0.012, 0.006],
            ],
            [
                [x, floor - 0.18, 0.006],
                [x, floor - 0.012, TRAY_REACH - 0.03],
            ],
        ));
    }
    let mut part = Part::builder(id)
        .element(Element::new("channel", channel, "tray").interior())
        .element(Element::new("brackets", Geometry::union_all(brackets), "rib").interior());
    let slots = [
        "cable-black",
        "cable-red",
        "cable-blue",
        "cable-black",
        "cable-blue",
    ];
    for k in 0..cables.min(5) {
        let z = 0.04 + 0.055 * f64::from(k);
        let radius = [0.012, 0.009, 0.011, 0.014, 0.008][k as usize];
        part = part.element(
            Element::new(
                format!("cable-{k}"),
                cable(length, z, radius, k + 1),
                slots[k as usize],
            )
            .interior(),
        );
    }
    if looped {
        let x = half - 0.35;
        let y = top + 0.011;
        part = part.element(
            Element::new(
                "loop",
                Geometry::sweep_curve(
                    Profile2D::circle(0.011, 10),
                    Spine3D::catenary(
                        [-x, y, TRAY_REACH + 0.006],
                        [x, y, TRAY_REACH + 0.006],
                        0.26,
                        24,
                    ),
                ),
                "cable-red",
            )
            .interior(),
        );
    }
    part.build()
}

/// A pipe run on a wall from `X = 0` to `length`: a blue pipe at 0.35 m and
/// a yellow one at 0.48 m, [`PIPE_OUT`] off the wall, flanged at each of
/// `flanges` and clamped to the wall between them, each end turning into
/// the wall. A `valve` puts a hand wheel on the yellow pipe there.
///
/// # Errors
///
/// What the part refuses.
pub fn pipe_run(
    id: &str,
    length: f64,
    flanges: &[f64],
    valve: Option<f64>,
) -> Result<Part, ValidationError> {
    let mut part = Part::builder(id);
    for (name, y, radius, slot) in [
        ("low", 0.35, 0.045, "pipe-blue"),
        ("high", 0.48, 0.035, "pipe-yellow"),
    ] {
        let mut pipe = vec![rod_x(radius, 0.0, length, y, PIPE_OUT, 20)];
        for x in [0.0, length] {
            // The elbow into the wall.
            pipe.push(rod_z(radius, 0.0, PIPE_OUT, x, y, 20));
        }
        let mut fittings = Vec::new();
        for x in flanges
            .iter()
            .copied()
            .filter(|x| *x > 0.1 && *x < length - 0.1)
        {
            fittings.push(rod_x(radius + 0.022, x - 0.025, x + 0.025, y, PIPE_OUT, 20));
        }
        part = part
            .element(
                Element::new(format!("pipe-{name}"), Geometry::union_all(pipe), slot).interior(),
            )
            .element(
                Element::new(
                    format!("flanges-{name}"),
                    match fittings.len() {
                        0 => rod_x(radius + 0.022, 0.0, 0.05, y, PIPE_OUT, 20),
                        1 => fittings.remove(0),
                        _ => Geometry::union_all(fittings),
                    },
                    "rib",
                )
                .interior(),
            );
    }
    let mut clamps = Vec::new();
    let mut stops: Vec<f64> = vec![0.0];
    stops.extend(
        flanges
            .iter()
            .copied()
            .filter(|x| *x > 0.1 && *x < length - 0.1),
    );
    stops.push(length);
    for pair in stops.windows(2) {
        let x = f64::midpoint(pair[0], pair[1]);
        clamps.push(boxed([x - 0.03, 0.29, 0.0], [x + 0.03, 0.54, 0.012]));
        clamps.push(boxed(
            [x - 0.015, 0.33, 0.0],
            [x + 0.015, 0.5, PIPE_OUT - 0.02],
        ));
    }
    part = part.element(Element::new("clamps", Geometry::union_all(clamps), "rib").interior());
    if let Some(x) = valve {
        let (y, z) = (0.48, PIPE_OUT);
        let wheel = Geometry::sweep_closed(
            circle(0.009, 8),
            (0..24).map(|k| {
                let a = std::f64::consts::TAU * f64::from(k) / 24.0;
                [x + 0.085 * a.cos(), y + 0.085 * a.sin(), z + 0.15]
            }),
        );
        let mut parts = vec![
            wheel,
            rod_z(0.012, z, z + 0.15, x, y, 12),
            bevelled(
                [x - 0.06, y - 0.06, z - 0.06],
                [x + 0.06, y + 0.06, z + 0.06],
                0.015,
            ),
        ];
        for k in 0..3 {
            let a = std::f64::consts::TAU * f64::from(k) / 3.0;
            parts.push(Geometry::sweep(
                circle(0.006, 6),
                [
                    [x, y, z + 0.15],
                    [x + 0.08 * a.cos(), y + 0.08 * a.sin(), z + 0.15],
                ],
            ));
        }
        part = part
            .element(Element::new("valve-body", parts.remove(2), "rib").interior())
            .element(Element::new("valve-wheel", Geometry::union_all(parts), "valve").interior());
    }
    part.build()
}

/// A handrail on a wall from `X = 0` to `length` at [`RAIL`], on a bracket
/// at each of `brackets`, each end turning back into the wall.
///
/// # Errors
///
/// What the part refuses.
pub fn handrail(id: &str, length: f64, brackets: &[f64]) -> Result<Part, ValidationError> {
    let [y, out] = RAIL;
    let bar = Spine3D::filleted(
        [
            [0.0, y, 0.0],
            [0.08, y, out],
            [length - 0.08, y, out],
            [length, y, 0.0],
        ],
        0.05,
        4,
    )?;
    let mut fixings = Vec::new();
    for x in brackets
        .iter()
        .copied()
        .filter(|x| *x > 0.2 && *x < length - 0.2)
    {
        fixings.push(rod_z(0.011, 0.0, out, x, y - 0.045, 10));
        fixings.push(rod_x(0.011, x - 0.011, x + 0.011, y - 0.022, out, 10));
        fixings.push(Geometry::sweep(
            circle(0.009, 8),
            [[x, y - 0.045, out], [x, y - 0.01, out]],
        ));
        fixings.push(bevelled(
            [x - 0.04, y - 0.08, 0.0],
            [x + 0.04, y - 0.01, 0.01],
            0.003,
        ));
    }
    let mut part = Part::builder(id).element(
        Element::new(
            "bar",
            Geometry::sweep_curve(Profile2D::circle(0.02, 14), bar),
            "rib",
        )
        .interior(),
    );
    if !fixings.is_empty() {
        part =
            part.element(Element::new("brackets", Geometry::union_all(fixings), "rib").interior());
    }
    part.build()
}

/// A deck grating panel 2.4 m along `X` and 1.2 m across, 1 cm high, its
/// middle at the part origin, with angle edging along both long sides.
///
/// # Errors
///
/// What the part refuses.
pub fn grating(id: &str, length: f64) -> Result<Part, ValidationError> {
    let half = length * 0.5;
    Part::builder(id)
        .element(
            Element::new(
                "grating",
                boxed([-half, 0.0, -0.6], [half, 0.01, 0.6]),
                "grating",
            )
            .interior(),
        )
        .element(
            Element::new(
                "edging",
                Geometry::union_all([
                    boxed([-half, 0.0, -0.635], [half, 0.013, -0.6]),
                    boxed([-half, 0.0, 0.6], [half, 0.013, 0.635]),
                ]),
                "rib",
            )
            .interior(),
        )
        .build()
}

/// A vent grille low on a wall, 0.6 by 0.24 m: a frame, six slats and the
/// dark duct behind them, centred on `X` in the wall's frame.
///
/// # Errors
///
/// What the part refuses.
pub fn grille(id: &str) -> Result<Part, ValidationError> {
    let (x, y0, y1) = (0.3, 0.04, 0.28);
    let frame = Geometry::union_all([
        boxed([-x, y0, 0.0], [x, y0 + 0.025, 0.022]),
        boxed([-x, y1 - 0.025, 0.0], [x, y1, 0.022]),
        boxed([-x, y0, 0.0], [-x + 0.025, y1, 0.022]),
        boxed([x - 0.025, y0, 0.0], [x, y1, 0.022]),
    ]);
    let slats: Vec<Geometry> = (0..6)
        .map(|k| {
            let y = y0 + 0.04 + 0.03 * f64::from(k);
            boxed([-x + 0.025, y, 0.004], [x - 0.025, y + 0.012, 0.018])
        })
        .collect();
    Part::builder(id)
        .element(Element::new("frame", frame, "rib").interior())
        .element(Element::new("slats", Geometry::union_all(slats), "rib").interior())
        .element(
            Element::new(
                "duct",
                boxed(
                    [-x + 0.025, y0 + 0.025, 0.0],
                    [x - 0.025, y1 - 0.025, 0.003],
                ),
                "dark",
            )
            .interior(),
        )
        .build()
}

/// A steam vent: a stub of pipe out of the wall ending in a nozzle, in the
/// wall's frame at the part origin.
///
/// # Errors
///
/// What the part refuses.
pub fn vent(id: &str) -> Result<Part, ValidationError> {
    Part::builder(id)
        .element(
            Element::new(
                "stub",
                Geometry::union_all([
                    rod_z(0.03, 0.0, 0.12, 0.0, 0.0, 16),
                    rod_z(0.05, 0.0, 0.012, 0.0, 0.0, 16),
                ]),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "nozzle",
                Geometry::revolve(
                    vec![[0.0, 0.0], [0.03, 0.0], [0.042, 0.05], [0.0, 0.05]],
                    16,
                )
                .placed(
                    Pose::at([0.0, 0.0, 0.12])
                        .rotated(DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)),
                ),
                "dark",
            )
            .interior(),
        )
        .build()
}

/// The section's band of colour, `length` long and centred on `X` in the
/// wall's frame, standing 6 mm off the wall at [`BAND`].
///
/// # Errors
///
/// What the part refuses.
pub fn band(id: &str, length: f64) -> Result<Part, ValidationError> {
    let half = length * 0.5;
    Part::builder(id)
        .element(
            Element::new(
                "band",
                bevelled([-half, BAND[0], 0.0], [half, BAND[1], 0.006], 0.002),
                "band",
            )
            .interior(),
        )
        .build()
}

/// A kick plate `length` long along a wall's foot, centred on `X` in the
/// wall's frame: a painted strip [`KICK`] high standing 12 mm off the wall
/// with its top edge bevelled, where boots, trolleys and mops wear the paint
/// to the steel and the dirt of the deck gathers.
///
/// # Errors
///
/// What the part refuses.
pub fn kick(id: &str, length: f64) -> Result<Part, ValidationError> {
    let half = length * 0.5;
    Part::builder(id)
        .element(
            Element::new(
                "kick",
                bevelled([-half, 0.0, 0.0], [half, KICK, 0.012], 0.003),
                "rib",
            )
            .interior(),
        )
        .build()
}

/// One of each piece, at the hab's corridor sizes.
///
/// # Errors
///
/// The first piece that does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        rib("station:rib", 1.125, 2.8)?,
        chamfer("station:chamfer", 2.15, 2.8, false)?,
        chamfer("station:light-bay", 2.15, 2.8, true)?,
        light_strip("station:light-strip")?,
        light_panel("station:light-panel")?,
        light_glow("station:light-glow")?,
        light_guide("station:light-guide")?,
        light_lamp("station:light-lamp")?,
        light_strip_of("station:light-strip-short", 0.6)?,
        tray("station:tray", 2.15, 4, false)?,
        tray("station:tray-loop", 2.15, 3, true)?,
        pipe_run("station:pipe-run", 7.0, &[2.4, 4.8], Some(6.0))?,
        handrail("station:handrail", 7.0, &[2.4, 4.8])?,
        grating("station:grating", 2.4)?,
        grille("station:grille")?,
        vent("station:vent")?,
        band("station:band", 2.15)?,
        kick("station:kick", 2.15)?,
    ])
}

/// The structure's definitions: the hab's walls, the ceiling, the deck and
/// its grating, the ribs, the hazard paint and the band, the light, the
/// trays, cables and pipes, and the small lit lamps.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    use ParamValue::{Color, Float};
    let mut out = Vec::new();
    let mut put =
        |key: &str, definition: MaterialDefinition| out.push((key.to_owned(), definition));
    let mut hab = tuned(
        "library:station-panel",
        &[
            ("color", Color([0.46, 0.45, 0.42])),
            ("accent", Color([0.20, 0.22, 0.24])),
            ("grime", Float(0.85)),
            ("wear", Float(0.5)),
        ],
    );
    lived_in(&mut hab, 0.5);
    put("station:panel-hab", hab);
    let mut cabin = tuned(
        "library:station-panel",
        &[
            ("color", Color([0.52, 0.50, 0.46])),
            ("accent", Color([0.30, 0.22, 0.14])),
            ("grime", Float(0.7)),
            ("wear", Float(0.42)),
        ],
    );
    lived_in(&mut cabin, 0.3);
    put("station:panel-cabin", cabin);
    // Painted, not bare: a ceiling of bare plate mirrors a room whose only
    // bright things are its own lamps, and reads black past them.
    put(
        "station:ceiling",
        tuned(
            "library:painted-metal",
            &[("color", Color([0.36, 0.37, 0.38])), ("wear", Float(0.18))],
        ),
    );
    let mut grating = tuned(
        "library:deck-grating",
        &[
            ("color", Color([0.5, 0.51, 0.52])),
            ("void", Float(0.35)),
            ("wear", Float(0.6)),
        ],
    );
    grating.parallax_depth = 0.045;
    put("station:grating", grating);
    put(
        "station:deck-plate",
        tuned("library:tread-plate", &[("rust", Float(0.18))]),
    );
    // Gunmetal, worn at the arrises and knocks rather than flaked all over.
    put(
        "station:rib",
        tuned(
            "library:painted-metal",
            &[("color", Color([0.15, 0.16, 0.17])), ("wear", Float(0.32))],
        ),
    );
    put(
        "station:hazard",
        tuned("library:hazard-paint", &[("wear", Float(0.65))]),
    );
    // A threshold every crossing walks over: worn to the steel where the
    // feet go.
    put(
        "station:hazard-floor",
        tuned("library:hazard-paint", &[("wear", Float(0.92))]),
    );
    put(
        "station:band-hab",
        tuned(
            "library:hazard-paint",
            &[
                ("color_a", Color([0.75, 0.45, 0.06])),
                ("stripes", Float(0.0)),
                ("wear", Float(0.35)),
            ],
        ),
    );
    // A cool tube behind a frosted lens, the same white the strip's light
    // is; the game takes it to amber and an eighth on the night shift.
    let mut light = super::base().materials["library:emissive-strip"].clone();
    light.base_color = [0.86, 0.93, 1.0];
    light.emissive = [7.4, 8.6, 10.0];
    put("station:light-strip", light);
    // Powder-coated, as the bunk's frame is: bare anodised trays read black
    // with nothing bright about them to mirror.
    put(
        "station:tray",
        tuned(
            "library:painted-metal",
            &[("color", Color([0.2, 0.21, 0.22])), ("wear", Float(0.3))],
        ),
    );
    for (key, color) in [
        ("station:cable-black", [0.03, 0.03, 0.03]),
        ("station:cable-red", [0.36, 0.04, 0.03]),
        ("station:cable-blue", [0.04, 0.10, 0.30]),
    ] {
        put(
            key,
            tuned("library:moulded-polymer", &[("color", Color(color))]),
        );
    }
    put(
        "station:valve",
        tuned(
            "library:painted-metal",
            &[("color", Color([0.45, 0.05, 0.03])), ("wear", Float(0.6))],
        ),
    );
    put(
        "station:seal",
        tuned(
            "library:moulded-polymer",
            &[("color", Color([0.035, 0.035, 0.035]))],
        ),
    );
    for (key, color) in [
        ("station:pipe-blue", [0.10, 0.22, 0.40]),
        ("station:pipe-yellow", [0.62, 0.48, 0.10]),
    ] {
        put(
            key,
            tuned(
                "library:painted-metal",
                &[("color", Color(color)), ("wear", Float(0.45))],
            ),
        );
    }
    for (key, base, glow) in [
        ("station:lamp-red", [1.0, 0.1, 0.06], [1.5, 0.05, 0.02]),
        ("station:lamp-green", [0.3, 1.0, 0.45], [0.6, 5.0, 1.4]),
        ("station:guide-lens", [1.0, 0.6, 0.25], [1.6, 0.8, 0.2]),
        ("station:lamp-warm", [1.0, 0.78, 0.55], [6.0, 3.4, 1.4]),
    ] {
        let mut lamp = base_lamp();
        lamp.base_color = base;
        lamp.emissive = glow;
        put(key, lamp);
    }
    let mut screen = super::base().materials["library:screen"].clone();
    screen.emissive = [1.2, 2.6, 3.2];
    put("station:screen", screen);
    out
}

/// Weather a wall panel `dirt` of the way to a corridor's worst.
///
/// The panel graph's own dirt repeats with its 2.4 m panels, so its stains
/// come round as even dots of one size. Over it go grime gathered where the
/// wall meets the deck and in every corner and seam the meshes make, rising
/// in a ragged band from the deck, and dirt in broad patches metres across
/// that no two panels share.
fn lived_in(panel: &mut MaterialDefinition, dirt: f32) {
    panel.smart = Some(ashlar::SmartProfile {
        edge_wear: 0.2,
        cavity_grime: 0.5 + 0.4 * dirt,
        moss: 0.0,
        rising_damp: 0.6 * dirt,
        tint_variation: 0.1,
        micro_detail: 0.25,
    });
    panel.anti_tiling = Some(ashlar::AntiTiling {
        stochastic: false,
        rotate: false,
        cells_per_repeat: 2.0,
        macro_metres: 5.0,
        macro_strength: 0.08 + 0.25 * dirt,
    });
}

/// The library's strip light, for a small lit lamp of another colour.
fn base_lamp() -> MaterialDefinition {
    super::base().materials["library:emissive-strip"].clone()
}
