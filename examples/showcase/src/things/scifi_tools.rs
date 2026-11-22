//! `scifi:tool`: a spanner, a driver, a meter and a cutter, each with a hook.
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
    vec![Arc::new(Tool::new())]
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
