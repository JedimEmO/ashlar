//! The dock's kit: the boarding tube's liner and the shuttle's hatch at its
//! end, the airlock's heavy door dressing, its cycle panel and beacon, and
//! the painted pallet line on the dock hall's deck.
//!
//! The collar is a box room like any other, so its tube is a liner standing
//! in it: an extruded ring that fills the box's corners, round over the head
//! and nearly square at the deck, with a rib ring standing out of it at a
//! steady pitch. The liner is authored along `X` with its middle on `Z = 0`
//! and the deck at `Y = 0`.
//!
//! Everything that hangs on a wall is authored in that wall's frame, as the
//! rest of the kit is: the wall face at `Z = 0` and the room towards `+Z`.

use std::f64::consts::{FRAC_PI_2, TAU};

use ashlar::{Element, Geometry, MaterialDefinition, ParamValue, Part, Pose, ValidationError};
use glam::DQuat;

use super::{bevelled, boxed, circle, profile_along_x, rod_z, rounded, solid, tuned};

/// The boarding tube's inside: half its width at the deck, its crown's
/// height and the radius its upper corners turn on.
pub const TUBE: [f64; 3] = [0.9, 2.45, 0.75];
/// The pitch of the liner's rib rings along the tube.
pub const RING_PITCH: f64 = 0.6;
/// How far a rib ring stands out of the liner.
const RING_DEPTH: f64 = 0.07;
/// The height of the shuttle hatch's middle above the deck.
pub const HATCH_MIDDLE: f64 = 1.15;

/// The tube's inside `[z, y]`, counter-clockwise: half `a` wide, `top` high,
/// its upper corners turned on `big` and its lower ones on a few
/// centimetres, from `floor` up.
fn tube_profile(a: f64, top: f64, big: f64, floor: f64) -> Vec<[f64; 2]> {
    let small = 0.06;
    let mut out = Vec::new();
    let mut arc = |centre: [f64; 2], radius: f64, from: f64| {
        for k in 0..=8 {
            let t = from + FRAC_PI_2 * f64::from(k) / 8.0;
            out.push([centre[0] + radius * t.cos(), centre[1] + radius * t.sin()]);
        }
    };
    arc([a - small, floor + small], small, -FRAC_PI_2);
    arc([a - big, top - big], big, 0.0);
    arc([-a + big, top - big], big, FRAC_PI_2);
    arc([-a + small, floor + small], small, std::f64::consts::PI);
    out
}

/// A profile `[z, y]` extruded along `+X` from `x0` to `x1`.
fn prism_x(profile: Vec<[f64; 2]>, x0: f64, x1: f64) -> Geometry {
    Geometry::extrude(profile, x1 - x0).placed(Pose::at([x0, 0.0, 0.0]).rotated(profile_along_x()))
}

/// The boarding tube's liner, in the hull's plates, `length` along `+X` from
/// its origin, in a box
/// `2 * half` wide and `height` clear: the box less the tube, with a rib ring
/// every [`RING_PITCH`] from a half pitch in, open at the deck, and a flat
/// flange at its `+X` end round a doorway `door` wide and high.
///
/// None of it collides: the walker meets the room's own walls a few
/// centimetres behind the liner's foot.
///
/// # Errors
///
/// What the part refuses.
pub fn collar_liner(
    id: &str,
    length: f64,
    half: f64,
    height: f64,
    door: [f64; 2],
) -> Result<Part, ValidationError> {
    let [a, top, big] = TUBE;
    let outer = vec![[-half, 0.0], [half, 0.0], [half, height], [-half, height]];
    let flange = 0.08;
    let body = prism_x(outer.clone(), 0.0, length - flange).subtract(prism_x(
        tube_profile(a, top, big, -0.05),
        -0.01,
        length,
    ));
    let inside = tube_profile(a, top, big, -0.2);
    let hole = tube_profile(a - RING_DEPTH, top - RING_DEPTH, big - RING_DEPTH, -0.3);
    let mut rings = Vec::new();
    let mut x = RING_PITCH * 0.5;
    while x < length - flange - 0.1 {
        rings.push(
            prism_x(inside.clone(), x - 0.05, x + 0.05)
                .intersect(prism_x(outer.clone(), x - 0.06, x + 0.06))
                .subtract(prism_x(hole.clone(), x - 0.07, x + 0.07)),
        );
        x += RING_PITCH;
    }
    // The end flange, a plate across the box round the doorway, with a lip
    // standing out round the opening.
    let [w, h] = door;
    let opening = vec![
        [-w * 0.5, -0.1],
        [w * 0.5, -0.1],
        [w * 0.5, h],
        [-w * 0.5, h],
    ];
    let lip = vec![
        [-w * 0.5 - 0.08, -0.1],
        [w * 0.5 + 0.08, -0.1],
        [w * 0.5 + 0.08, h + 0.08],
        [-w * 0.5 - 0.08, h + 0.08],
    ];
    let end = prism_x(outer, length - flange, length)
        .union(prism_x(
            lip,
            length - flange - 0.06,
            length - flange + 0.001,
        ))
        .subtract(prism_x(opening, length - flange - 0.1, length + 0.01));
    Part::builder(id)
        .element(Element::new("liner", body, "hull").interior())
        .element(Element::new("rings", Geometry::union_all(rings), "rib").interior())
        .element(Element::new("flange", end, "rib").interior())
        .build()
}

/// The sealed hatch of the docked shuttle on the collar's end wall: a heavy
/// ring round a door disc with a hand wheel and a small port, eight locking
/// dogs round the ring, a hazard ring on its face and a green lamp over it
/// that says the shuttle is docked. In the wall's frame, the ring's middle
/// [`HATCH_MIDDLE`] over the deck.
///
/// # Errors
///
/// What the part refuses.
pub fn shuttle_hatch(id: &str) -> Result<Part, ValidationError> {
    let y = HATCH_MIDDLE;
    let ring = rod_z(0.84, 0.0, 0.12, 0.0, y, 40).subtract(rod_z(0.62, -0.01, 0.13, 0.0, y, 40));
    let hazard = rod_z(0.8, 0.12, 0.124, 0.0, y, 40).subtract(rod_z(0.7, 0.11, 0.13, 0.0, y, 40));
    let disc = rod_z(0.615, 0.0, 0.07, 0.0, y, 40)
        .subtract(rod_z(0.5, 0.062, 0.08, 0.0, y, 40).subtract(rod_z(0.49, 0.05, 0.09, 0.0, y, 40)))
        .subtract(rod_z(0.09, 0.05, 0.08, 0.0, y + 0.36, 20).cut_material("dark"));
    let wheel = Geometry::sweep_closed(
        circle(0.014, 8),
        (0..28).map(|k| {
            let t = TAU * f64::from(k) / 28.0;
            [0.2 * t.cos(), y + 0.2 * t.sin(), 0.16]
        }),
    );
    let mut spokes = vec![wheel, rod_z(0.035, 0.07, 0.17, 0.0, y, 14)];
    for k in 0..4 {
        let t = TAU * f64::from(k) / 4.0 + 0.4;
        spokes.push(Geometry::sweep(
            circle(0.01, 8),
            [[0.0, y, 0.16], [0.19 * t.cos(), y + 0.19 * t.sin(), 0.16]],
        ));
    }
    let dogs: Vec<Geometry> = (0..8)
        .map(|k| {
            let t = TAU * f64::from(k) / 8.0 + TAU / 16.0;
            bevelled([-0.045, -0.07, 0.0], [0.045, 0.07, 0.07], 0.01).placed(
                Pose::at([0.74 * t.cos(), y + 0.74 * t.sin(), 0.12])
                    .rotated(DQuat::from_rotation_z(t + FRAC_PI_2)),
            )
        })
        .collect();
    Part::builder(id)
        .element(solid("ring", ring, "rib").interior())
        .element(Element::new("hazard-ring", hazard, "hazard").interior())
        .element(Element::new("door", disc, "door").interior())
        .element(Element::new("wheel", Geometry::union_all(spokes), "valve").interior())
        .element(Element::new("dogs", Geometry::union_all(dogs), "rib").interior())
        .element(
            Element::new(
                "port",
                rod_z(0.085, 0.045, 0.052, 0.0, y + 0.36, 20),
                "seal",
            )
            .interior(),
        )
        .element(
            Element::new(
                "lamp",
                rounded([-0.1, y + 0.93, 0.0], [0.1, y + 1.0, 0.035], 0.008),
                "lamp-green",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// What makes a bulkhead an airlock's: in the bulkhead's own frame (see
/// [`super::doors::bulkhead`]), three locking clamps on each housing beside
/// the opening, a pressure gauge on each housing, a red cycle lamp over each
/// and the coolant line that feeds the seals rising out of the deck.
///
/// # Errors
///
/// What the part refuses.
pub fn airlock_dressing(id: &str) -> Result<Part, ValidationError> {
    let proud = super::doors::BULKHEAD_FRAME[2];
    let mut clamps = Vec::new();
    let mut gauges = Vec::new();
    let mut lamps = Vec::new();
    for side in [-1.0, 1.0] {
        let x = side * 0.93;
        for y in [0.45, 1.15, 1.85] {
            clamps.push(bevelled(
                [x - 0.06, y - 0.09, proud],
                [x + 0.06, y + 0.09, proud + 0.06],
                0.012,
            ));
            clamps.push(rod_z(0.018, proud + 0.06, proud + 0.075, x, y, 10));
        }
        gauges.push(rod_z(0.075, proud, proud + 0.045, side * 1.4, 1.6, 24));
        lamps.push(rounded(
            [side * 1.4 - 0.12, 2.42, proud],
            [side * 1.4 + 0.12, 2.48, proud + 0.03],
            0.006,
        ));
    }
    let faces: Vec<Geometry> = [-1.0, 1.0]
        .into_iter()
        .map(|side| rod_z(0.06, proud + 0.045, proud + 0.048, side * 1.4, 1.6, 24))
        .collect();
    let line = Geometry::union_all([
        rod_z(0.03, proud, proud + 0.09, -1.62, 0.3, 14),
        Geometry::cylinder(0.03, 0.3, 14).placed(Pose::at([-1.62, 0.0, proud + 0.09])),
        Geometry::cylinder(0.045, 0.03, 14).placed(Pose::at([-1.62, 0.0, proud + 0.09])),
    ]);
    Part::builder(id)
        .element(Element::new("clamps", Geometry::union_all(clamps), "rib").interior())
        .element(Element::new("gauges", Geometry::union_all(gauges), "rib").interior())
        .element(
            Element::new("dials", Geometry::union_all(faces), "screen")
                .interior()
                .standalone(),
        )
        .element(
            Element::new("cycle-lamps", Geometry::union_all(lamps), "lamp-red")
                .interior()
                .standalone(),
        )
        .element(Element::new("line", line, "pipe-yellow").interior())
        .build()
}

/// The airlock's cycle panel on a wall, its middle at the part origin: a
/// hazard-bordered box with a screen and a large button, the two together
/// the element `panel` the walker presses.
///
/// # Errors
///
/// What the part refuses.
pub fn cycle_panel(id: &str) -> Result<Part, ValidationError> {
    let border = bevelled([-0.22, -0.3, 0.0], [0.22, 0.3, 0.05], 0.008)
        .subtract(boxed([-0.19, -0.27, 0.04], [0.19, 0.27, 0.06]));
    Part::builder(id)
        .element(Element::new("border", border, "hazard").interior())
        .element(
            Element::new(
                "housing",
                boxed([-0.19, -0.27, 0.0], [0.19, 0.27, 0.045]),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "panel",
                Geometry::union_all([
                    rounded([-0.14, 0.0, 0.04], [0.14, 0.2, 0.05], 0.004),
                    rod_z(0.05, 0.04, 0.07, 0.0, -0.13, 20),
                ]),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// An amber rotating beacon under a ceiling, its lens's middle at the part
/// origin: a base plate, a lens dome and a wire cage round it.
///
/// # Errors
///
/// What the part refuses.
pub fn beacon(id: &str) -> Result<Part, ValidationError> {
    let mut cage = Vec::new();
    for k in 0..4 {
        let t = TAU * f64::from(k) / 4.0;
        let (x, z) = (0.075 * t.cos(), 0.075 * t.sin());
        cage.push(Geometry::sweep(
            circle(0.005, 6),
            [[x, -0.07, z], [x, 0.07, z]],
        ));
    }
    cage.push(Geometry::sweep_closed(
        circle(0.005, 6),
        (0..16).map(|k| {
            let t = TAU * f64::from(k) / 16.0;
            [0.075 * t.cos(), -0.07, 0.075 * t.sin()]
        }),
    ));
    Part::builder(id)
        .element(
            Element::new(
                "base",
                Geometry::cylinder(0.1, 0.03, 24).placed(Pose::at([0.0, 0.07, 0.0])),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "lens",
                Geometry::revolve(
                    vec![
                        [0.0, -0.06],
                        [0.05, -0.06],
                        [0.06, 0.0],
                        [0.06, 0.07],
                        [0.0, 0.07],
                    ],
                    20,
                ),
                "guide",
            )
            .interior()
            .standalone(),
        )
        .element(Element::new("cage", Geometry::union_all(cage), "rib").interior())
        .build()
}

/// A painted pallet bay on the deck, `size` across `X` and `Z` with its
/// middle at the part origin: a border of striped paint 8 cm wide and 3 mm
/// thick, with a corner mark in each corner.
///
/// # Errors
///
/// What the part refuses.
pub fn pallet_line(id: &str, size: [f64; 2]) -> Result<Part, ValidationError> {
    let [x, z] = [size[0] * 0.5, size[1] * 0.5];
    let (w, t) = (0.08, 0.003);
    let border = Geometry::union_all([
        boxed([-x, 0.0, -z], [x, t, -z + w]),
        boxed([-x, 0.0, z - w], [x, t, z]),
        boxed([-x, 0.0, -z + w], [-x + w, t, z - w]),
        boxed([x - w, 0.0, -z + w], [x, t, z - w]),
    ]);
    let corners: Vec<Geometry> = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
        .into_iter()
        .map(|[sx, sz]| {
            let (cx, cz) = (sx * (x - 0.25), sz * (z - 0.25));
            boxed(
                [cx - 0.09, 0.0, cz - 0.09],
                [cx + 0.09, t + 0.001, cz + 0.09],
            )
        })
        .collect();
    Part::builder(id)
        .element(Element::new("border", border, "hazard-floor").interior())
        .element(Element::new("marks", Geometry::union_all(corners), "hazard").interior())
        .build()
}

/// An I-beam's section `[z, y]`, `width` across and `depth` deep, its top
/// at `y = 0` and its middle on `z = 0`.
fn i_beam(width: f64, depth: f64) -> Vec<[f64; 2]> {
    let (w, t, web) = (width * 0.5, 0.018, 0.012);
    vec![
        [-w, 0.0],
        [-w, -t],
        [-web, -t],
        [-web, -depth + t],
        [-w, -depth + t],
        [-w, -depth],
        [w, -depth],
        [w, -depth + t],
        [web, -depth + t],
        [web, -t],
        [w, -t],
        [w, 0.0],
    ]
}

/// A travelling crane under a hall's ceiling, in the hall's frame: two
/// I-beam rails along `X` from `x0` to `x1` at `rails[0]` and `rails[1]`
/// across, their tops at `top`, hung from the ceiling `ceiling` high every
/// [`RING_PITCH`] times four; a hazard-striped bridge beam across them at
/// `x = 0`, and on it a hoist at `hoist` across with its hook let down to
/// `hook` over the deck.
///
/// # Errors
///
/// What the part refuses.
pub fn gantry(
    id: &str,
    span: [f64; 2],
    rails: [f64; 2],
    levels: [f64; 2],
    hoist: f64,
    hook: f64,
) -> Result<Part, ValidationError> {
    let ([x0, x1], [top, ceiling]) = (span, levels);
    let rail = |z: f64| {
        Geometry::extrude(
            i_beam(0.14, 0.2)
                .into_iter()
                .map(|[a, b]| [a + z, b + top])
                .collect::<Vec<_>>(),
            x1 - x0,
        )
        .placed(Pose::at([x0, 0.0, 0.0]).rotated(profile_along_x()))
    };
    let mut hangers = Vec::new();
    let mut x = x0 + 0.3;
    while x < x1 {
        for z in rails {
            hangers.push(boxed(
                [x - 0.03, top, z - 0.03],
                [x + 0.03, ceiling, z + 0.03],
            ));
            hangers.push(boxed(
                [x - 0.08, ceiling - 0.012, z - 0.08],
                [x + 0.08, ceiling, z + 0.08],
            ));
        }
        x += RING_PITCH * 4.0;
    }
    let (za, zb) = (rails[0].min(rails[1]), rails[0].max(rails[1]));
    let bridge = boxed(
        [-0.13, top - 0.2 - 0.26, za - 0.1],
        [0.13, top - 0.2, zb + 0.1],
    );
    let trucks = Geometry::union_all([za, zb].map(|z| {
        bevelled(
            [-0.3, top - 0.24, z - 0.12],
            [0.3, top - 0.2, z + 0.12],
            0.01,
        )
    }));
    let block = bevelled(
        [-0.16, top - 0.46 - 0.3, hoist - 0.14],
        [0.16, top - 0.46, hoist + 0.14],
        0.02,
    );
    let drum = rod_z(0.07, hoist - 0.2, hoist + 0.2, 0.0, top - 0.6, 16);
    let low = top - 0.76;
    let cable: Vec<Geometry> = [-0.03, 0.03]
        .into_iter()
        .map(|x| Geometry::sweep(circle(0.006, 6), [[x, low, hoist], [x, hook + 0.2, hoist]]))
        .collect();
    let sheave = rod_z(0.07, hoist - 0.03, hoist + 0.03, 0.0, hook + 0.2, 14).union(boxed(
        [-0.09, hook + 0.12, hoist - 0.045],
        [0.09, hook + 0.24, hoist + 0.045],
    ));
    let hooked = Geometry::sweep(
        circle(0.018, 8),
        (0..=10).map(|k| {
            let t = std::f64::consts::PI * (0.15 + 1.1 * f64::from(k) / 10.0);
            [0.06 * t.cos(), hook + 0.06 * t.sin() - 0.06, hoist]
        }),
    )
    .union(boxed(
        [-0.015, hook - 0.01, hoist - 0.015],
        [0.015, hook + 0.14, hoist + 0.015],
    ));
    Part::builder(id)
        .element(
            Element::new(
                "rails",
                Geometry::union_all([rail(rails[0]), rail(rails[1])]),
                "rib",
            )
            .interior(),
        )
        .element(Element::new("hangers", Geometry::union_all(hangers), "rib").interior())
        .element(Element::new("bridge", bridge, "hazard").interior())
        .element(Element::new("trucks", trucks, "rib").interior())
        .element(Element::new("hoist", block.union(drum), "pipe-yellow").interior())
        .element(Element::new("cable", Geometry::union_all(cable), "cable-black").interior())
        .element(Element::new("hook", sheave.union(hooked), "valve").interior())
        .build()
}

/// One of each piece, at the dock's sizes.
///
/// # Errors
///
/// The first piece that does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        collar_liner("station:collar-liner", 2.75, 1.0, 2.8, [1.6, 2.2])?,
        shuttle_hatch("station:shuttle-hatch")?,
        airlock_dressing("station:airlock-dressing")?,
        cycle_panel("station:cycle-panel")?,
        beacon("station:beacon")?,
        pallet_line("station:pallet-line", [3.0, 1.6])?,
        gantry(
            "station:gantry",
            [-4.0, 4.0],
            [-1.5, 1.5],
            [2.42, 2.8],
            -0.5,
            1.7,
        )?,
    ])
}

/// The dock's paint: its walls, rougher and dirtier than the hab's, its
/// worn tread-plate deck and the orange-red band. The collar's liner wears
/// the hull's plates and the pallet bay the worn threshold paint.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    use ParamValue::{Color, Float};
    vec![
        (
            "station:panel-dock".to_owned(),
            tuned(
                "library:station-panel",
                &[
                    ("color", Color([0.40, 0.40, 0.38])),
                    ("accent", Color([0.24, 0.20, 0.16])),
                    ("grime", Float(1.0)),
                    ("wear", Float(0.7)),
                ],
            ),
        ),
        (
            "station:dock-deck".to_owned(),
            tuned("library:tread-plate", &[("rust", Float(0.4))]),
        ),
        (
            "station:band-dock".to_owned(),
            tuned(
                "library:hazard-paint",
                &[
                    ("color_a", Color([0.70, 0.20, 0.05])),
                    ("stripes", Float(0.0)),
                    ("wear", Float(0.55)),
                ],
            ),
        ),
    ]
}
