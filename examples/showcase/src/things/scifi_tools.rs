//! `scifi:tool`: a spanner, a driver, a meter and a cutter, each with a hook; and
//! `scifi:hand-tool`: a datapad, a scanner, a torque driver and a sample tray, what the
//! station's crew carry in their hands at their work.
//!
//! A tool is drawn upright in its own frame, its working end at the bottom
//! and the eye it hangs from at the top, its flat side facing `+Z`: so it
//! hangs from a peg by its eye. Lying flat it is turned onto its back, its
//! length along `X`, as a tool lies on a bench. Every piece's extents are
//! known as it is drawn, so the footprint is the tool's own.
//!
//! The family wears slots the sci-fi kit already binds: `steel` for the
//! forged and machined parts, `rubber` and `case` for grips and housings,
//! `screen` for the meter's display.

#![allow(
    clippy::unnecessary_literal_bound,
    reason = "a family's names are literals"
)]

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use ashlar::glam::{DMat3, DQuat, DVec3};
use ashlar::{Element, Geometry, Part, Pose, UvMode, ValidationError};
use ashlar_things::{
    Family, ParamRange, ParamSpec, REST, StateSpec, Thing, ThingClass, ThingRequest,
};

use super::outdoors::{
    DETAIL, Extent, family_basics, family_struct, finish, is_merged, join, moved, states,
};
use super::{Params, coarse, cube, fine, middle, rounded};

/// The tool families.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![Arc::new(Tool::new()), Arc::new(HandTool::new())]
}

/// The tools a `scifi:tool` may be.
pub const TOOLS: &[&str] = &["spanner", "driver", "meter", "cutter"];

const TOOL_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "tool",
        range: ParamRange::Choice(TOOLS),
        doc: "which tool",
    },
    DETAIL,
];

const TOOL_STATES: &[StateSpec] = states!("rest", ["flat", "hung"], "flat");

family_struct!(
    /// `scifi:tool`: a hand tool of the station's workshops, hung on a tool
    /// wall or lying on a bench.
    Tool,
    ThingClass::small()
);

/// A tool as drawn upright: its pieces with their slots, its extents, its
/// hook, and the boxes its far levels draw (the first is all level 2 draws).
struct Drawn {
    pieces: Vec<(&'static str, Geometry, &'static str)>,
    extent: Extent,
    hook: [f64; 3],
    boxes: Vec<([f64; 3], [f64; 3])>,
}

/// A disc of `radius` through `[x, y]`, standing out along `Z` from `z0` to
/// `z1`.
fn disc(radius: f64, z: [f64; 2], x: f64, y: f64, segments: u32) -> Geometry {
    Geometry::cylinder(radius, z[1] - z[0], segments)
        .placed(Pose::at([x, y, z[0]]).rotated(DQuat::from_rotation_x(FRAC_PI_2)))
}

/// A combination spanner 21 cm long: an open jaw at its foot, a flat
/// handle, and a ring at its head it hangs from.
fn spanner(merged: bool) -> Drawn {
    let (n, t) = (if merged { 10 } else { 24 }, 0.0045);
    let head = disc(0.024, [-t, t], 0.0, 0.03, n)
        .subtract(cube([-0.0095, -0.01, -0.01], [0.0095, 0.028, 0.01]));
    let handle = if merged {
        cube([-0.011, 0.045, -0.0035], [0.011, 0.185, 0.0035])
    } else {
        rounded([-0.011, 0.045, -0.0035], [0.011, 0.185, 0.0035], 0.003, 2)
    };
    let ring = disc(0.017, [-t, t], 0.0, 0.195, n).subtract(disc(
        0.009,
        [-0.01, 0.01],
        0.0,
        0.195,
        if merged { 6 } else { 12 },
    ));
    let mut extent = Extent::new();
    extent.add_box([-0.024, 0.006, -t], [0.024, 0.212, t]);
    Drawn {
        pieces: vec![
            ("head", head, "steel"),
            ("handle", handle, "steel"),
            ("ring", ring, "steel"),
        ],
        extent,
        hook: [0.0, 0.202, 0.0],
        boxes: vec![
            ([-0.011, 0.04, -t], [0.011, 0.19, t]),
            ([-0.024, 0.006, -t], [0.024, 0.054, t]),
            ([-0.017, 0.178, -t], [0.017, 0.212, t]),
        ],
    }
}

/// A driver 24 cm long: a flat blade on a steel shaft, a ferrule, a moulded
/// handle with a rubber grip, and a tab with an eye at its end.
fn driver(merged: bool) -> Drawn {
    let n = if merged { 8 } else { 12 };
    let blade = cube([-0.003, 0.0, -0.0008], [0.003, 0.014, 0.0008]);
    let shaft = Geometry::cylinder(0.0035, 0.1, if merged { 6 } else { 12 })
        .placed(Pose::at([0.0, 0.01, 0.0]));
    let handle = Geometry::revolve(
        vec![
            [0.0, 0.104],
            [0.008, 0.104],
            [0.008, 0.118],
            [0.012, 0.12],
            [0.0145, 0.135],
            [0.0145, 0.2],
            [0.011, 0.222],
            [0.0, 0.226],
        ],
        n,
    );
    let tab = disc(0.0075, [-0.003, 0.003], 0.0, 0.232, n);
    let tab = if merged {
        tab
    } else {
        tab.subtract(disc(0.004, [-0.01, 0.01], 0.0, 0.232, 6))
    };
    let mut pieces = vec![
        ("blade", blade, "steel"),
        ("shaft", shaft, "steel"),
        ("handle", handle, "case"),
        ("tab", tab, "case"),
    ];
    if !merged {
        pieces.push((
            "grip",
            Geometry::revolve(
                vec![[0.0, 0.14], [0.0155, 0.142], [0.0155, 0.188], [0.0, 0.19]],
                n,
            ),
            "rubber",
        ));
    }
    let mut extent = Extent::new();
    extent.add_box([-0.0155, 0.0, -0.0155], [0.0155, 0.2395, 0.0155]);
    Drawn {
        pieces,
        extent,
        hook: [0.0, 0.234, 0.0],
        boxes: vec![
            ([-0.012, 0.104, -0.012], [0.012, 0.226, 0.012]),
            ([-0.0035, 0.0, -0.0035], [0.0035, 0.104, 0.0035]),
        ],
    }
}

/// A meter in a rubber holster: a moulded body with a display, a dial and
/// three probe jacks, and a tab with an eye at its head.
fn meter(merged: bool) -> Drawn {
    let seg = if merged { 1 } else { 2 };
    let mut holster = rounded([-0.044, 0.0, -0.019], [0.044, 0.155, 0.019], 0.008, seg);
    if !merged {
        holster = holster.subtract(cube([-0.036, 0.012, 0.008], [0.036, 0.145, 0.03]));
    }
    let body = cube([-0.037, 0.012, -0.012], [0.037, 0.145, 0.0145]);
    let screen = cube([-0.028, 0.1, 0.0145], [0.028, 0.135, 0.0165]);
    let dial = disc(
        0.016,
        [0.0145, 0.02],
        0.0,
        0.065,
        if merged { 8 } else { 16 },
    );
    let tab = cube([-0.012, 0.15, -0.004], [0.012, 0.178, 0.004]);
    let tab = if merged {
        tab
    } else {
        tab.subtract(disc(0.005, [-0.01, 0.01], 0.0, 0.168, 8))
    };
    let mut pieces = vec![
        ("holster", holster, "rubber"),
        ("body", body, "case"),
        ("display", screen, "screen"),
        ("dial", dial, "rubber"),
        ("tab", tab, "rubber"),
    ];
    if !merged {
        let jacks = join([-0.02, 0.0, 0.02].map(|x| disc(0.005, [0.0145, 0.018], x, 0.026, 8)));
        pieces.push(("jacks", jacks, "status_red"));
    }
    let mut extent = Extent::new();
    extent.add_box([-0.044, 0.0, -0.019], [0.044, 0.178, 0.02]);
    Drawn {
        pieces,
        extent,
        hook: [0.0, 0.171, 0.0],
        boxes: vec![
            ([-0.044, 0.0, -0.019], [0.044, 0.155, 0.019]),
            ([-0.012, 0.155, -0.004], [0.012, 0.178, 0.004]),
        ],
    }
}

/// Side cutters: two pointed jaws on a pivot, two rubber-sleeved handles
/// spreading from it, and an eye at the end of the left one.
fn cutter(merged: bool) -> Drawn {
    let n = if merged { 8 } else { 16 };
    let jaw = |side: f64| {
        let (inner, outer) = (side * 0.0004, side * 0.014);
        let tip = side * 0.0035;
        Geometry::hull(vec![
            [inner, 0.0, -0.004],
            [tip, 0.0, -0.004],
            [inner, 0.0, 0.004],
            [tip, 0.0, 0.004],
            [inner, 0.045, -0.006],
            [outer, 0.045, -0.006],
            [inner, 0.045, 0.006],
            [outer, 0.045, 0.006],
        ])
    };
    let jaws = Geometry::union_all([jaw(-1.0), jaw(1.0)]);
    let pivot = disc(0.011, [-0.007, 0.007], 0.0, 0.05, n);
    let sleeve = super::hearth::circle(0.0065, if merged { 6 } else { 12 });
    let handles = Geometry::union_all([-1.0, 1.0].map(|side: f64| {
        Geometry::sweep(
            sleeve.clone(),
            [
                [side * 0.006, 0.055, 0.0],
                [side * 0.03, 0.12, 0.0],
                [side * 0.036, 0.19, 0.0],
            ],
        )
    }));
    let eye = disc(0.007, [-0.0025, 0.0025], -0.036, 0.2, n);
    let eye = if merged {
        eye
    } else {
        eye.subtract(disc(0.0035, [-0.01, 0.01], -0.036, 0.2, 8))
    };
    let mut extent = Extent::new();
    extent.add_box([-0.0435, 0.0, -0.007], [0.0435, 0.2075, 0.007]);
    Drawn {
        pieces: vec![
            ("jaws", jaws, "steel"),
            ("pivot", pivot, "steel"),
            ("handles", handles, "rubber"),
            ("eye", eye, "steel"),
        ],
        extent,
        hook: [-0.036, 0.203, 0.0],
        boxes: vec![
            ([-0.0435, 0.0, -0.007], [0.0435, 0.2075, 0.007]),
            ([-0.014, 0.0, -0.006], [0.014, 0.061, 0.006]),
        ],
    }
}

/// The turn of a tool lying flat: its length along `X`, its back down.
fn flat() -> DQuat {
    DQuat::from_mat3(&DMat3::from_cols(DVec3::Z, DVec3::X, DVec3::Y))
}

/// `extent` turned by `turn`, as the bounds of its eight corners.
fn turned(extent: &Extent, turn: DQuat) -> Extent {
    let mut e = Extent::new();
    for x in [extent.lo.x, extent.hi.x] {
        for y in [extent.lo.y, extent.hi.y] {
            for z in [extent.lo.z, extent.hi.z] {
                e.add((turn * DVec3::new(x, y, z)).to_array());
            }
        }
    }
    e
}

impl Tool {
    /// The tool drawn upright.
    fn drawn(request: &ThingRequest, params: &Params) -> Drawn {
        let merged = is_merged(request);
        match params.choice("tool") {
            "spanner" => spanner(merged),
            "driver" => driver(merged),
            "meter" => meter(merged),
            _ => cutter(merged),
        }
    }

    /// How the tool rests: upright on its hook, or flat on its back.
    fn turn(request: &ThingRequest) -> DQuat {
        if request.state_of(TOOL_STATES, REST) == "flat" {
            flat()
        } else {
            DQuat::IDENTITY
        }
    }
}

impl Family for Tool {
    family_basics!("scifi:tool", "tool", TOOL_PARAMS, TOOL_STATES, 4);

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, TOOL_PARAMS, self.id());
        turned(&Self::drawn(request, &params).extent, Self::turn(request)).size()
    }

    fn hook(&self, request: &ThingRequest) -> Option<[f64; 3]> {
        let params = Params::lenient(request, TOOL_PARAMS, self.id());
        let d = Self::drawn(request, &params);
        let turn = Self::turn(request);
        let e = turned(&d.extent, turn);
        Some((turn * DVec3::from_array(d.hook) + e.shift()).to_array())
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, TOOL_PARAMS, self.id())?;
        request.check_states(TOOL_STATES, self.id())?;
        let class = &self.class;
        let d = Self::drawn(request, &params);
        let turn = Self::turn(request);
        let on = Pose::default().rotated(turn);
        let mut part = Part::builder("scifi:tool");
        for (id, geometry, slot) in d.pieces {
            part = part.element(fine(
                Element::new(id, moved(geometry, on), slot).uv(UvMode::Box),
                class,
            ));
        }
        let light: Vec<Geometry> = d
            .boxes
            .iter()
            .map(|(lo, hi)| moved(cube(*lo, *hi), on))
            .collect();
        part = part.element(middle(
            Element::new("tool-light", join(light), "steel").uv(UvMode::Box),
            class,
        ));
        if let Some((lo, hi)) = d.boxes.first() {
            part = part.element(coarse(
                Element::new("tool-far", moved(cube(*lo, *hi), on), "steel"),
                class,
            ));
        }
        let extent = turned(&d.extent, turn);
        finish(self, part, &extent, &["tool"], &[], request)
    }
}

// ------------------------------------------------------------------ hand tool

/// The things a `scifi:hand-tool` may be.
pub const HAND_TOOLS: &[&str] = &["datapad", "scanner", "torque-driver", "sample-tray"];

const HAND_TOOL_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "tool",
        range: ParamRange::Choice(HAND_TOOLS),
        doc: "which thing",
    },
    DETAIL,
];

const HAND_TOOL_STATES: &[StateSpec] = states!("rest", ["flat", "stood"], "stood");

family_struct!(
    /// `scifi:hand-tool`: a thing a station's crew carry to their work and lay down
    /// beside it: a datapad, a scanner, a torque driver or a sample tray.
    ///
    /// Each is drawn as the settlement's hand tools are: upright, its head at the bottom
    /// and the end it is held by at the top, its front facing `+Z`. Stood, it stands so;
    /// lying `flat` it is on its back, its front up, its length along `X` with its head at
    /// `-x` and the middle of its length at the origin, and its width along `Z` from the
    /// origin's edge. In that laid frame each is held, in the convention of the template's
    /// `grip_of`, at:
    ///
    /// - `datapad`: the head is the end with the camera and the green lamp, the grip the
    ///   end in the thick rubber bumper. Both hands, the near one at `[0.1225, 0.0095,
    ///   0.097]`, in the middle of the bumper, its screen up between the hands.
    /// - `scanner`: the head is the housing with the sensor window on its end, the grip
    ///   the round rubber handle. One hand, at `[0.067, 0.025, 0.041]`.
    /// - `torque-driver`: the head is the ratchet with its square drive, the grip the
    ///   rubber handle with the adjusting cap at its end. One hand, at `[0.102, 0.02,
    ///   0.028]`.
    /// - `sample-tray`: the head is the end with the lit label on its wall, the grip the
    ///   end whose raised wall has a hand slot under a rubber-sleeved bar. Both hands, the
    ///   near one at `[0.215, 0.054, 0.13]`, on the bar.
    HandTool,
    ThingClass::small()
);

/// The datapad: a 28 by 19 cm slate in a moulded case, its screen on the front, a thick
/// rubber bumper round the end it is held by and a camera and a lamp at its head.
fn datapad(merged: bool) -> Drawn {
    let seg = if merged { 1 } else { 2 };
    let body = rounded([-0.095, 0.0, -0.008], [0.095, 0.28, 0.008], 0.006, seg);
    let bumper = rounded([-0.097, 0.245, -0.0095], [0.097, 0.28, 0.0095], 0.007, seg);
    let screen = cube([-0.08, 0.03, 0.008], [0.08, 0.235, 0.0095]);
    let mut pieces = vec![
        ("body", body, "case"),
        ("bumper", bumper, "rubber"),
        ("screen", screen, "screen"),
    ];
    if !merged {
        pieces.push((
            "camera",
            disc(0.006, [0.008, 0.0092], -0.05, 0.015, 12),
            "steel",
        ));
        pieces.push((
            "lamp",
            disc(0.004, [0.008, 0.0093], 0.06, 0.015, 8),
            "status_green",
        ));
    }
    let mut extent = Extent::new();
    extent.add_box([-0.097, 0.0, -0.0095], [0.097, 0.28, 0.0095]);
    Drawn {
        pieces,
        extent,
        hook: [0.0, 0.262, 0.0],
        boxes: vec![([-0.095, 0.0, -0.008], [0.095, 0.28, 0.008])],
    }
}

/// The scanner: a moulded housing with a sensor window across its end and a small display
/// on its front, on a neck, and a round rubber handle above.
fn scanner(merged: bool) -> Drawn {
    let seg = if merged { 1 } else { 2 };
    let n = if merged { 8 } else { 16 };
    let housing = rounded([-0.038, 0.0, -0.022], [0.038, 0.105, 0.022], 0.008, seg);
    let bumper = rounded([-0.041, -0.006, -0.025], [0.041, 0.014, 0.025], 0.005, seg);
    let window = cube([-0.026, -0.0065, -0.014], [0.026, -0.004, 0.014]);
    let neck = cube([-0.014, 0.1, -0.012], [0.014, 0.13, 0.012]);
    let handle = Geometry::revolve(
        vec![
            [0.0, 0.125],
            [0.016, 0.127],
            [0.018, 0.14],
            [0.018, 0.23],
            [0.014, 0.24],
            [0.0, 0.242],
        ],
        n,
    );
    let mut pieces = vec![
        ("housing", housing, "case"),
        ("bumper", bumper, "rubber"),
        ("window", window, "screen"),
        ("neck", neck, "steel"),
        ("handle", handle, "rubber"),
    ];
    if !merged {
        pieces.push((
            "display",
            cube([-0.026, 0.04, 0.022], [0.026, 0.09, 0.0235]),
            "screen",
        ));
        pieces.push((
            "lamp",
            disc(0.004, [0.022, 0.0245], 0.0, 0.026, 8),
            "status_green",
        ));
    }
    let mut extent = Extent::new();
    extent.add_box([-0.041, -0.0065, -0.025], [0.041, 0.242, 0.025]);
    Drawn {
        pieces,
        extent,
        hook: [0.0, 0.236, 0.0],
        boxes: vec![
            ([-0.041, -0.0065, -0.025], [0.041, 0.105, 0.025]),
            ([-0.018, 0.105, -0.018], [0.018, 0.242, 0.018]),
        ],
    }
}

/// The torque driver, 37 cm: a ratchet head with a square drive and a reversing lever, a
/// steel shank with the scale's window in it, and a rubber handle under an adjusting cap.
fn torque_driver(merged: bool) -> Drawn {
    let n = if merged { 10 } else { 24 };
    let m = if merged { 8 } else { 16 };
    let head = disc(0.028, [-0.008, 0.008], 0.0, 0.03, n);
    let drive = cube([-0.0065, 0.0235, -0.02], [0.0065, 0.0365, -0.008]);
    let shank = cube([-0.011, 0.055, -0.007], [0.011, 0.22, 0.007]);
    let handle = Geometry::revolve(
        vec![
            [0.0, 0.215],
            [0.013, 0.215],
            [0.016, 0.23],
            [0.0165, 0.345],
            [0.012, 0.36],
            [0.0, 0.362],
        ],
        m,
    );
    let mut pieces = vec![
        ("head", head, "steel"),
        ("drive", drive, "steel"),
        ("shank", shank, "steel"),
        ("handle", handle, "rubber"),
    ];
    if !merged {
        pieces.push((
            "lever",
            cube([-0.004, 0.018, 0.008], [0.004, 0.042, 0.011]),
            "status_red",
        ));
        pieces.push((
            "scale",
            cube([-0.007, 0.15, 0.007], [0.007, 0.205, 0.0085]),
            "screen",
        ));
        pieces.push((
            "cap",
            Geometry::revolve(
                vec![[0.0, 0.357], [0.0125, 0.357], [0.0125, 0.372], [0.0, 0.374]],
                m,
            ),
            "case",
        ));
    }
    let mut extent = Extent::new();
    extent.add_box([-0.028, 0.002, -0.02], [0.028, 0.374, 0.0165]);
    Drawn {
        pieces,
        extent,
        hook: [0.0, 0.366, 0.0],
        boxes: vec![
            ([-0.011, 0.055, -0.007], [0.011, 0.374, 0.007]),
            ([-0.028, 0.002, -0.008], [0.028, 0.058, 0.008]),
            ([-0.0165, 0.215, -0.0165], [0.0165, 0.362, 0.0165]),
        ],
    }
}

/// The sample tray, 44 by 26 cm: a shallow moulded tray of twelve pots in three rows,
/// each with a seedling, a raised wall at the end it is held by with a slot for the hand
/// under a sleeved bar, and a lit label on the wall at its head. Drawn upright, its floor
/// faces `+Z`, so laid flat its pots stand up.
fn sample_tray(merged: bool) -> Drawn {
    let n = if merged { 6 } else { 8 };
    // Hexagonal pots: twelve round ones and their seedlings are more than a small thing draws.
    let pot = 6;
    let base = cube([-0.13, 0.0, -0.004], [0.13, 0.44, 0.0]);
    // The walls and the raised end are one moulding; the bar over the hand's slot has a
    // rubber sleeve, which is where the tray is held.
    let walls = join([
        cube([-0.13, 0.0, 0.0], [-0.122, 0.43, 0.04]),
        cube([0.122, 0.0, 0.0], [0.13, 0.43, 0.04]),
        cube([-0.122, 0.0, 0.0], [0.122, 0.008, 0.04]),
        cube([-0.13, 0.43, 0.0], [0.13, 0.44, 0.055])
            .subtract(cube([-0.06, 0.42, 0.025], [0.06, 0.45, 0.045])),
    ]);
    let sleeve = Geometry::cylinder(0.007, 0.11, n)
        .placed(Pose::at([-0.055, 0.435, 0.05]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)));
    let mut pots = Vec::new();
    let mut leaves = Vec::new();
    for x in [-0.075, 0.0, 0.075] {
        for k in 0..4 {
            let y = 0.075 + 0.1 * f64::from(k);
            pots.push(disc(0.022, [0.0, 0.04], x, y, pot));
            if !merged {
                // Two leaves crossed over the pot, thin and splayed a little apart.
                leaves.push(cube(
                    [x - 0.017, y - 0.0015, 0.036],
                    [x + 0.017, y + 0.0015, 0.058],
                ));
                leaves.push(cube(
                    [x - 0.0015, y - 0.014, 0.036],
                    [x + 0.0015, y + 0.014, 0.06],
                ));
            }
        }
    }
    let mut pieces = vec![
        ("base", base, "case"),
        ("walls", walls, "case"),
        ("sleeve", sleeve, "rubber"),
        ("pots", join(pots), "rubber"),
        (
            "label",
            cube([-0.05, -0.002, 0.012], [0.05, 0.0, 0.03]),
            "screen",
        ),
    ];
    if !merged {
        pieces.push(("seedlings", join(leaves), "lettuce"));
    }
    let mut extent = Extent::new();
    extent.add_box([-0.13, -0.002, -0.004], [0.13, 0.442, 0.06]);
    Drawn {
        pieces,
        extent,
        hook: [0.0, 0.435, 0.05],
        boxes: vec![
            ([-0.13, 0.0, -0.004], [0.13, 0.44, 0.04]),
            ([-0.13, 0.43, 0.0], [0.13, 0.44, 0.055]),
        ],
    }
}

impl HandTool {
    /// The thing drawn upright.
    fn drawn(request: &ThingRequest, params: &Params) -> Drawn {
        let merged = is_merged(request);
        match params.choice("tool") {
            "datapad" => datapad(merged),
            "scanner" => scanner(merged),
            "torque-driver" => torque_driver(merged),
            _ => sample_tray(merged),
        }
    }

    /// How the thing rests: stood upright, or flat on its back.
    fn turn(request: &ThingRequest) -> DQuat {
        if request.state_of(HAND_TOOL_STATES, REST) == "flat" {
            flat()
        } else {
            DQuat::IDENTITY
        }
    }
}

impl Family for HandTool {
    family_basics!(
        "scifi:hand-tool",
        "tool",
        HAND_TOOL_PARAMS,
        HAND_TOOL_STATES,
        4
    );

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, HAND_TOOL_PARAMS, self.id());
        turned(&Self::drawn(request, &params).extent, Self::turn(request)).size()
    }

    fn hook(&self, request: &ThingRequest) -> Option<[f64; 3]> {
        let params = Params::lenient(request, HAND_TOOL_PARAMS, self.id());
        let d = Self::drawn(request, &params);
        let turn = Self::turn(request);
        let e = turned(&d.extent, turn);
        Some((turn * DVec3::from_array(d.hook) + e.shift()).to_array())
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, HAND_TOOL_PARAMS, self.id())?;
        request.check_states(HAND_TOOL_STATES, self.id())?;
        let class = &self.class;
        let d = Self::drawn(request, &params);
        let turn = Self::turn(request);
        let on = Pose::default().rotated(turn);
        let mut part = Part::builder("scifi:hand-tool");
        for (id, geometry, slot) in d.pieces {
            part = part.element(fine(
                Element::new(id, moved(geometry, on), slot).uv(UvMode::Box),
                class,
            ));
        }
        let light: Vec<Geometry> = d
            .boxes
            .iter()
            .map(|(lo, hi)| moved(cube(*lo, *hi), on))
            .collect();
        part = part.element(middle(
            Element::new("tool-light", join(light), "case").uv(UvMode::Box),
            class,
        ));
        if let Some((lo, hi)) = d.boxes.first() {
            part = part.element(coarse(
                Element::new("tool-far", moved(cube(*lo, *hi), on), "case"),
                class,
            ));
        }
        let extent = turned(&d.extent, turn);
        finish(self, part, &extent, &["tool"], &[], request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where `grip_of` says each thing is held, in its laid frame, and the point held
    /// as drawn upright: the middle of the bumper, of the handle, or of the hand's slot.
    const GRIPS: [(&str, [f64; 3], [f64; 3]); 4] = [
        ("datapad", [0.1225, 0.0095, 0.097], [0.0, 0.2625, 0.0]),
        ("scanner", [0.067, 0.025, 0.041], [0.0, 0.185, 0.0]),
        ("torque-driver", [0.102, 0.02, 0.028], [0.0, 0.29, 0.0]),
        ("sample-tray", [0.215, 0.054, 0.13], [0.0, 0.435, 0.05]),
    ];

    #[test]
    fn a_hand_tool_lies_with_its_head_at_minus_x_and_its_grip_inside_it() {
        let family = HandTool::new();
        for (tool, grip, held) in GRIPS {
            let request = ThingRequest::seeded(0)
                .with_param("tool", ashlar_things::Value::Choice(tool.into()))
                .with_state("rest", "flat");
            let params = Params::of(&request, HAND_TOOL_PARAMS, family.id()).expect("params");
            let d = HandTool::drawn(&request, &params);
            let turn = flat();
            let laid = turned(&d.extent, turn);
            let shift = laid.shift();
            // The head, drawn at the bottom of the upright frame, lies at `-x`.
            let head = turn * DVec3::new(0.0, d.extent.lo.y, 0.0) + shift;
            assert!(head.x < -0.1, "{tool}: head at {head}");
            let [length, height, width] = family.footprint(&request);
            assert!(
                grip[0].abs() < length * 0.5 && grip[1] < height && grip[2] < width,
                "{tool}: the grip {grip:?} is outside {length} by {height} by {width}"
            );
            assert!(grip[0] > 0.0, "{tool}: held by the end away from its head");
            let at = turn * DVec3::from_array(held) + shift;
            assert!(
                at.distance(DVec3::from_array(grip)) < 1e-3,
                "{tool}: held at {at}, and grip_of is to say {grip:?}"
            );
            family.make(&request).expect("a hand tool");
        }
    }
}
