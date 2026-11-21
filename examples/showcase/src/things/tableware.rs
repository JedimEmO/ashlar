//! Tableware and cutlery: plates, bowls, cups, tankards and jugs in earthenware and pewter,
//! knives, spoons and forks; and the sci-fi kit's tray, mug and spork.
//!
//! A poor house turns its plates, bowls and cups in wood: `ware = wood` puts the same shape
//! in the `furniture_inner` slot. Left unset, `ware` is earthenware and draws nothing from
//! the seed, so every request made before the choice existed makes the same piece.
//!
//! The breadth that rides on the same machinery. Each vessel is a revolve of a meridian
//! drawn as a potter would: a foot ring, a well or a belly, a rolled rim, so the rim reads
//! round at arm's length. Handles are sweeps of an oval section along a curve that leaves
//! the body and comes back to it. Cutlery is cut from a flat outline a few millimetres
//! thick with its edges bevelled, and a spoon's bowl is a dish cut out of a lens.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a family's names are literals"
)]

use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use ashlar::glam::DQuat;
use ashlar::{Axis, CapBevel, Collision, Element, Geometry, Part, Pose, UvMode, ValidationError};
use ashlar_things::{
    Family, ParamRange, ParamSpec, StateSpec, Thing, ThingClass, ThingRequest, Value,
};

use super::{Params, coarse, cube, fine, meta, middle};

/// The families of this module.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    [
        Ware::Plate,
        Ware::Bowl,
        Ware::Cup,
        Ware::Tankard,
        Ware::Jug,
        Ware::Knife,
        Ware::Spoon,
        Ware::Fork,
        Ware::Tray,
        Ware::Mug,
        Ware::Spork,
    ]
    .into_iter()
    .map(|ware| Arc::new(Tableware::new(ware)) as Arc<dyn Family>)
    .collect()
}

/// Which piece of tableware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ware {
    /// `village:plate`.
    Plate,
    /// `village:bowl`.
    Bowl,
    /// `village:cup`.
    Cup,
    /// `village:tankard`.
    Tankard,
    /// `village:jug`.
    Jug,
    /// `village:knife`.
    Knife,
    /// `village:spoon`.
    Spoon,
    /// `village:fork`.
    Fork,
    /// `scifi:tray`.
    Tray,
    /// `scifi:mug`.
    Mug,
    /// `scifi:spork`.
    Spork,
}

/// A tableware family.
pub struct Tableware {
    ware: Ware,
    class: ThingClass,
}

impl Tableware {
    /// The family making `ware`.
    #[must_use]
    pub fn new(ware: Ware) -> Self {
        let class = match ware {
            Ware::Knife | Ware::Spoon | Ware::Fork | Ware::Spork => ThingClass::tiny(),
            _ => ThingClass::small(),
        };
        Self { ware, class }
    }
}

const SIZE: &[ParamSpec] = &[ParamSpec {
    name: "size",
    range: ParamRange::Float([0.0, 1.0]),
    doc: "small to large within the piece's usual sizes",
}];

/// The plate's, bowl's and cup's parameters: their size, and whether they are turned in wood.
const WARE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "size",
        range: ParamRange::Float([0.0, 1.0]),
        doc: "small to large within the piece's usual sizes",
    },
    ParamSpec {
        name: "ware",
        range: ParamRange::Choice(&["earthenware", "wood"]),
        doc: "glazed earthenware, or turned wood for a poor house; earthenware when unset",
    },
];

/// What `ware` may be.
const WARES: [&str; 2] = ["earthenware", "wood"];

const NO_STATES: &[StateSpec] = &[];

/// Segments round a vessel.
const ROUND: u32 = 28;

impl Tableware {
    /// The piece's size share, `0..=1`.
    fn size(&self, request: &ThingRequest) -> f64 {
        Params::lenient(&self.bare(request), SIZE, self.id()).float("size")
    }

    /// Whether the piece may be turned in wood: a plate, a bowl or a cup.
    fn takes_ware(&self) -> bool {
        matches!(self.ware, Ware::Plate | Ware::Bowl | Ware::Cup)
    }

    /// The request without `ware`, which is read apart from the drawn parameters so an
    /// unset request stays earthenware and draws exactly what it always drew.
    fn bare(&self, request: &ThingRequest) -> ThingRequest {
        let mut bare = request.clone();
        if self.takes_ware() {
            bare.params.remove("ware");
        }
        bare
    }

    /// Whether the request asks for wood.
    fn wooden(&self, request: &ThingRequest) -> bool {
        self.takes_ware()
            && request
                .params
                .get("ware")
                .and_then(Value::choice)
                .is_some_and(|ware| ware == "wood")
    }

    /// Radius and height of the body, and how far a handle reaches past it.
    fn dims(&self, s: f64) -> (f64, f64, f64) {
        let lerp = |a: f64, b: f64| a + (b - a) * s;
        match self.ware {
            Ware::Plate => (lerp(0.10, 0.135), 0.028, 0.0),
            Ware::Bowl => (lerp(0.065, 0.11), lerp(0.05, 0.075), 0.0),
            Ware::Cup => (lerp(0.036, 0.045), lerp(0.07, 0.09), 0.032),
            Ware::Tankard => (lerp(0.045, 0.055), lerp(0.12, 0.15), 0.045),
            Ware::Jug => (lerp(0.07, 0.09), lerp(0.19, 0.24), 0.05),
            Ware::Mug => (lerp(0.04, 0.046), lerp(0.09, 0.11), 0.036),
            Ware::Tray => (lerp(0.17, 0.2), 0.028, 0.0),
            Ware::Knife => (lerp(0.20, 0.23), 0.012, 0.0),
            Ware::Spoon => (lerp(0.17, 0.2), 0.022, 0.0),
            Ware::Fork => (lerp(0.18, 0.205), 0.016, 0.0),
            Ware::Spork => (lerp(0.15, 0.17), 0.016, 0.0),
        }
    }

    /// How far a handle stands past the body, as a share of its `dims` reach: what the
    /// footprint holds.
    fn handle_out(&self) -> f64 {
        match self.ware {
            Ware::Cup => 0.84,
            Ware::Jug => 0.72,
            Ware::Tankard => 0.75,
            _ => 1.0,
        }
    }

    fn slot(&self, request: &ThingRequest) -> &'static str {
        if self.wooden(request) {
            return "furniture_inner";
        }
        match self.ware {
            Ware::Tankard | Ware::Knife | Ware::Spoon | Ware::Fork => "pewter",
            Ware::Tray | Ware::Mug => "case",
            Ware::Spork => "anodised",
            _ => "ceramic",
        }
    }
}

/// A meridian turned about Y, centred on `[x, z]`.
fn turned(profile: Vec<[f64; 2]>, segments: u32, x: f64, z: f64) -> Geometry {
    Geometry::revolve(profile, segments).placed(Pose::at([x, 0.0, z]))
}

/// A handle: an oval section swept along a curve from `from` out to `reach` past it and back
/// down to `to`, in the XY plane at `z`, standing out toward +X.
fn handle(from: [f64; 2], to: [f64; 2], reach: f64, z: f64, thick: [f64; 2]) -> Geometry {
    let steps = 10;
    let path: Vec<[f64; 3]> = (0..=steps)
        .map(|k| {
            let t = f64::from(k) / f64::from(steps);
            let a = PI * t;
            // A D: out and round, the top a little fuller than the bottom.
            let x = from[0] + (to[0] - from[0]) * t + reach * a.sin() * (1.0 - 0.15 * t);
            let y = from[1] + (to[1] - from[1]) * (0.5 - 0.5 * a.cos());
            [x, y, z]
        })
        .collect();
    let section: Vec<[f64; 2]> = (0..8)
        .map(|k| {
            let a = 2.0 * PI * f64::from(k) / 8.0;
            [thick[0] * a.cos(), thick[1] * a.sin()]
        })
        .collect();
    Geometry::sweep(section, path)
}

/// A flat piece of cutlery: `outline` in plan `[x, z]`, `thick` metres thick, its edges
/// bevelled, lying on the table.
fn flat(outline: Vec<[f64; 2]>, thick: f64) -> Geometry {
    Geometry::extrude(outline, thick).with_cap_bevel(CapBevel::chamfer(thick * 0.3))
}

/// A spoon's bowl: a lens of plan `[a, b]` half-axes, `depth` deep, with a dish cut into
/// its top, centred on `[x, z]`, its underside on y = 0.
fn spoon_bowl(x: f64, z: f64, a: f64, b: f64, depth: f64) -> Geometry {
    // The hull of a half ellipsoid hanging under its rim.
    let lens = |a: f64, b: f64, lift: f64| {
        let mut points = vec![[x, lift, z]];
        for j in 0..3 {
            let s = FRAC_PI_2 * f64::from(j) / 3.0;
            for i in 0..12 {
                let t = 2.0 * PI * f64::from(i) / 12.0;
                points.push([
                    x + a * t.cos() * s.cos(),
                    lift + depth * (1.0 - s.sin()),
                    z + b * t.sin() * s.cos(),
                ]);
            }
        }
        Geometry::hull(points)
    };
    lens(a, b, 0.0).subtract(lens(a - 0.0025, b - 0.0025, 0.0022))
}

impl Family for Tableware {
    fn id(&self) -> &str {
        match self.ware {
            Ware::Plate => "village:plate",
            Ware::Bowl => "village:bowl",
            Ware::Cup => "village:cup",
            Ware::Tankard => "village:tankard",
            Ware::Jug => "village:jug",
            Ware::Knife => "village:knife",
            Ware::Spoon => "village:spoon",
            Ware::Fork => "village:fork",
            Ware::Tray => "scifi:tray",
            Ware::Mug => "scifi:mug",
            Ware::Spork => "scifi:spork",
        }
    }

    fn kind(&self) -> &str {
        match self.ware {
            Ware::Plate | Ware::Tray => "plate",
            Ware::Bowl => "bowl",
            Ware::Cup | Ware::Mug => "cup",
            Ware::Tankard => "tankard",
            Ware::Jug => "jug",
            Ware::Knife => "knife",
            Ware::Spoon | Ware::Spork => "spoon",
            Ware::Fork => "fork",
        }
    }

    fn class(&self) -> &ThingClass {
        &self.class
    }

    fn params(&self) -> &[ParamSpec] {
        if self.takes_ware() { WARE_PARAMS } else { SIZE }
    }

    fn states(&self) -> &[StateSpec] {
        NO_STATES
    }

    fn variants(&self) -> u32 {
        4
    }

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let (r, h, reach) = self.dims(self.size(request));
        let reach = reach * self.handle_out();
        match self.ware {
            // Cutlery lies along X, its width deep.
            Ware::Knife => [r, h, 0.018],
            Ware::Spoon => [r, h, 0.046],
            Ware::Fork => [r, h, 0.028],
            Ware::Spork => [r, h, 0.04],
            Ware::Tray => [r * 2.0, h, r * 1.4],
            // A mug's lid stands on its rim.
            Ware::Mug => [r * 2.0 + reach, h + 0.004, r * 2.0],
            _ => [r * 2.0 + reach, h, r * 2.0],
        }
    }

    #[allow(
        clippy::too_many_lines,
        clippy::needless_late_init,
        reason = "eleven pieces in one match, each setting its own stand-in"
    )]
    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        if self.takes_ware()
            && let Some(ware) = request.params.get("ware")
            && !ware.choice().is_some_and(|name| WARES.contains(&name))
        {
            return Err(super::refused(
                &format!("{}.params[ware]", self.id()),
                format!("{ware:?} is not one of {WARES:?}"),
            ));
        }
        Params::of(&self.bare(request), SIZE, self.id())?;
        let s = self.size(request);
        let (r, h, reach) = self.dims(s);
        let class = &self.class;
        let slot = self.slot(request);
        let [a, u, d] = self.footprint(request);
        // A vessel's axis, its handle to +X.
        let (cx, cz) = (-reach * self.handle_out() * 0.5, d * 0.5);
        let mut fine_parts: Vec<Element> = Vec::new();
        let mut light: Vec<Element> = Vec::new();
        let stand: Geometry;
        let cyl = |element: Element| element.uv(UvMode::Cylindrical { axis: Axis::Y });
        match self.ware {
            Ware::Plate => {
                let profile = vec![
                    [0.0, 0.004],
                    [r * 0.40, 0.004],
                    [r * 0.42, 0.0],
                    [r * 0.48, 0.0],
                    [r * 0.50, 0.005],
                    [r * 0.66, 0.011],
                    [r * 0.93, 0.021],
                    [r, 0.026],
                    [r * 0.985, 0.028],
                    [r * 0.94, 0.0265],
                    [r * 0.66, 0.016],
                    [r * 0.57, 0.0105],
                    [0.0, 0.0105],
                ];
                fine_parts.push(
                    cyl(Element::new("plate", turned(profile, ROUND, cx, cz), slot))
                        .collision(Collision::Bounds),
                );
                light.push(cyl(Element::new(
                    "plate-light",
                    turned(
                        vec![
                            [0.0, 0.0],
                            [r * 0.5, 0.0],
                            [r, 0.026],
                            [r * 0.95, 0.028],
                            [r * 0.6, 0.011],
                            [0.0, 0.011],
                        ],
                        16,
                        cx,
                        cz,
                    ),
                    slot,
                )));
                stand = turned(
                    vec![[0.0, 0.0], [r, 0.0], [r, 0.02], [0.0, 0.02]],
                    6,
                    cx,
                    cz,
                );
            }
            Ware::Bowl => {
                let profile = vec![
                    [0.0, 0.006],
                    [r * 0.36, 0.006],
                    [r * 0.38, 0.0],
                    [r * 0.46, 0.0],
                    [r * 0.48, 0.008],
                    [r * 0.72, h * 0.32],
                    [r * 0.92, h * 0.70],
                    [r, h * 0.96],
                    [r * 0.985, h],
                    [r * 0.95, h * 0.985],
                    [r * 0.87, h * 0.70],
                    [r * 0.66, h * 0.36],
                    [r * 0.40, h * 0.17],
                    [0.0, h * 0.15],
                ];
                fine_parts.push(
                    cyl(Element::new("bowl", turned(profile, ROUND, cx, cz), slot))
                        .collision(Collision::Bounds),
                );
                light.push(cyl(Element::new(
                    "bowl-light",
                    turned(
                        vec![
                            [0.0, 0.0],
                            [r * 0.45, 0.0],
                            [r, h],
                            [r * 0.94, h],
                            [r * 0.5, h * 0.18],
                            [0.0, h * 0.16],
                        ],
                        16,
                        cx,
                        cz,
                    ),
                    slot,
                )));
                stand = turned(
                    vec![[0.0, 0.0], [r * 0.7, 0.0], [r, h], [0.0, h]],
                    6,
                    cx,
                    cz,
                );
            }
            Ware::Cup | Ware::Mug | Ware::Tankard => {
                let wall = if self.ware == Ware::Tankard {
                    0.0035
                } else {
                    0.004
                };
                // A tankard's hoops stand proud of its wall, inside the footprint.
                let r = if self.ware == Ware::Tankard {
                    r - 0.003
                } else {
                    r
                };
                let mut profile = vec![
                    [0.0, 0.004],
                    [r * 0.8, 0.004],
                    [r * 0.82, 0.0],
                    [r * 0.94, 0.0],
                    [r, 0.008],
                ];
                if self.ware == Ware::Cup {
                    // A tulip: in at the waist, out at the lip.
                    profile.extend([[r * 0.93, h * 0.45], [r, h * 0.93]]);
                } else {
                    profile.push([r, h * 0.94]);
                }
                profile.extend([[r - wall * 0.2, h], [r - wall, h * 0.995]]);
                if self.ware == Ware::Cup {
                    profile.push([r * 0.93 - wall, h * 0.45]);
                }
                profile.extend([[r * 0.97 - wall, h * 0.1], [0.0, h * 0.08]]);
                // A tankard's hoops cost a turn of their own, so its body turns in twenty.
                let sides = if self.ware == Ware::Tankard {
                    20
                } else {
                    ROUND
                };
                let mut body = turned(profile, sides, cx, cz);
                if self.ware == Ware::Tankard {
                    // Raised hoops round the body.
                    let hoop = |y: f64| {
                        turned(
                            vec![
                                [r - 0.001, y - 0.004],
                                [r + 0.0026, y],
                                [r - 0.001, y + 0.004],
                            ],
                            20,
                            cx,
                            cz,
                        )
                    };
                    body = Geometry::union_all([body, hoop(h * 0.18), hoop(h * 0.78)]);
                }
                let grip = handle(
                    [cx + r - 0.004, h * 0.8],
                    [cx + r - 0.004, h * 0.25],
                    if self.ware == Ware::Mug {
                        reach * 0.98
                    } else {
                        reach * 0.9
                    },
                    cz,
                    if self.ware == Ware::Mug {
                        [0.007, 0.004]
                    } else {
                        [0.0055, 0.0035]
                    },
                );
                let body = body.union(grip);
                let slot = if self.ware == Ware::Mug { "case" } else { slot };
                fine_parts.push(cyl(Element::new("body", body, slot)).collision(Collision::Bounds));
                light.push(cyl(Element::new(
                    "body-light",
                    turned(
                        vec![
                            [0.0, 0.0],
                            [r, 0.0],
                            [r, h],
                            [r - 0.004, h],
                            [r - 0.004, h * 0.1],
                            [0.0, h * 0.1],
                        ],
                        12,
                        cx,
                        cz,
                    ),
                    slot,
                )));
                if self.ware == Ware::Mug {
                    // A sip lid: a polymer disc with a slot.
                    let lid = turned(
                        vec![
                            [0.0, h - 0.004],
                            [r - wall + 0.0006, h - 0.004],
                            [r - wall + 0.0006, h + 0.002],
                            [r * 0.6, h + 0.004],
                            [0.0, h + 0.004],
                        ],
                        ROUND,
                        cx,
                        cz,
                    )
                    .subtract(cube(
                        [cx + r * 0.45, h - 0.01, cz - 0.006],
                        [cx + r * 0.7, h + 0.01, cz + 0.006],
                    ));
                    fine_parts.push(cyl(Element::new("lid", lid, "rubber")));
                }
                stand = turned(vec![[0.0, 0.0], [r, 0.0], [r, h], [0.0, h]], 6, cx, cz);
            }
            Ware::Jug => {
                let profile = vec![
                    [0.0, 0.005],
                    [r * 0.7, 0.005],
                    [r * 0.72, 0.0],
                    [r * 0.86, 0.0],
                    [r, h * 0.35],
                    [r * 0.94, h * 0.6],
                    [r * 0.66, h * 0.82],
                    [r * 0.68, h * 0.985],
                    [r * 0.67, h],
                    [r * 0.62, h * 0.99],
                    [r * 0.55, h * 0.9],
                    [r * 0.6, h * 0.82],
                    [r * 0.88, h * 0.6],
                    [r * 0.94, h * 0.35],
                    [r * 0.8, h * 0.06],
                    [0.0, h * 0.05],
                ];
                // Twenty sides: the jug's handle and spout carry its silhouette, and the class
                // allows a small thing 900 triangles.
                let body = turned(profile, 20, cx, cz);
                // The spout: a pinched lip on the rim opposite the handle, its channel cut.
                let lip = Geometry::hull([
                    [cx - r * 0.55, h * 0.93, cz - r * 0.2],
                    [cx - r * 0.55, h * 0.93, cz + r * 0.2],
                    [cx - r * 0.82, h * 1.0, cz],
                    [cx - r * 0.6, h * 0.995, cz - r * 0.12],
                    [cx - r * 0.6, h * 0.995, cz + r * 0.12],
                    [cx - r * 0.62, h * 0.9, cz],
                ])
                .subtract(
                    Geometry::cylinder(r * 0.07, h * 0.3, 12).placed(
                        Pose::at([cx - r * 0.5, h * 1.005, cz])
                            .rotated(DQuat::from_rotation_z(FRAC_PI_2 + 0.12)),
                    ),
                );
                let grip = handle(
                    [cx + r * 0.62, h * 0.86],
                    [cx + r * 0.95, h * 0.4],
                    reach,
                    cz,
                    [0.007, 0.0045],
                );
                fine_parts.push(
                    cyl(Element::new(
                        "body",
                        Geometry::union_all([body, lip, grip]),
                        slot,
                    ))
                    .collision(Collision::Bounds),
                );
                light.push(cyl(Element::new(
                    "body-light",
                    turned(
                        vec![
                            [0.0, 0.0],
                            [r * 0.9, 0.0],
                            [r, h * 0.35],
                            [r * 0.62, h * 0.85],
                            [r * 0.66, h],
                            [0.0, h],
                        ],
                        12,
                        cx,
                        cz,
                    ),
                    slot,
                )));
                stand = turned(
                    vec![[0.0, 0.0], [r, 0.0], [r * 0.7, h], [0.0, h]],
                    6,
                    cx,
                    cz,
                );
            }
            Ware::Tray => {
                let (x0, x1, z0, z1) = (-a * 0.5, a * 0.5, 0.0, d);
                let body = super::rounded([x0, 0.0, z0], [x1, h, z1], 0.01, 2);
                // Moulded wells: one large, two small.
                let wells = Geometry::union_all([
                    super::rounded(
                        [x0 + 0.015, 0.006, z0 + 0.015],
                        [x0 + a * 0.58, h + 0.01, z1 - 0.015],
                        0.012,
                        2,
                    ),
                    super::rounded(
                        [x0 + a * 0.62, 0.006, z0 + 0.015],
                        [x1 - 0.015, h + 0.01, d * 0.5 - 0.006],
                        0.01,
                        2,
                    ),
                    super::rounded(
                        [x0 + a * 0.62, 0.006, d * 0.5 + 0.006],
                        [x1 - 0.015, h + 0.01, z1 - 0.015],
                        0.01,
                        2,
                    ),
                ]);
                fine_parts.push(
                    Element::new("tray", body.subtract(wells), slot)
                        .uv(UvMode::Box)
                        .collision(Collision::Bounds),
                );
                light.push(
                    Element::new(
                        "tray-light",
                        super::rounded([x0, 0.0, z0], [x1, h, z1], 0.01, 1),
                        slot,
                    )
                    .uv(UvMode::Box),
                );
                stand = cube([x0, 0.0, z0], [x1, h, z1]);
            }
            Ware::Knife | Ware::Fork | Ware::Spoon | Ware::Spork => {
                // Lying along X, handle to -X, its head at +X, its plan's middle on z = d/2.
                let l = a;
                let m = d * 0.5;
                let thick = 0.0025;
                let handle_w = 0.0095;
                let head = match self.ware {
                    Ware::Knife => 0.42,
                    Ware::Fork => 0.36,
                    Ware::Spork => 0.34,
                    _ => 0.32,
                };
                let x0 = -l * 0.5;
                let neck = x0 + l * (1.0 - head);
                let mut outline = vec![
                    [x0 + 0.004, m - handle_w * 0.4],
                    [x0 + l * 0.3, m - handle_w * 0.5],
                    [neck - 0.01, m - 0.003],
                ];
                let mut cutters = Vec::new();
                let mut bowl = None;
                match self.ware {
                    Ware::Knife => {
                        outline.extend([
                            [neck, m - 0.009],
                            [x0 + l * 0.93, m - 0.009],
                            [x0 + l, m - 0.002],
                            [x0 + l * 0.98, m + 0.004],
                            [neck, m + 0.006],
                        ]);
                    }
                    Ware::Fork => {
                        let w = d * 0.5 - 0.0005;
                        outline.extend([
                            [neck + 0.012, m - w],
                            [x0 + l, m - w],
                            [x0 + l, m + w],
                            [neck + 0.012, m + w],
                        ]);
                        // Three slots between four tines.
                        for k in 0..3 {
                            let z = m - w + (2.0 * w) * (f64::from(k) + 1.0) / 4.0;
                            cutters.push(cube(
                                [x0 + l * 0.8, -0.01, z - 0.0011],
                                [x0 + l + 0.01, 0.01, z + 0.0011],
                            ));
                        }
                    }
                    _ => {
                        // A bowl at the head, the handle meeting its back.
                        let (ba, bb) = (l * head * 0.5, d * 0.5 - 0.0005);
                        bowl = Some(spoon_bowl(x0 + l - ba, m, ba, bb, 0.008));
                        outline.extend([
                            [x0 + l - ba * 1.6, m - 0.004],
                            [x0 + l - ba * 1.6, m + 0.004],
                        ]);
                        if self.ware == Ware::Spork {
                            for k in 0..2 {
                                let z = m - bb + (2.0 * bb) * (f64::from(k) + 1.0) / 3.0;
                                cutters.push(cube(
                                    [x0 + l - ba * 0.45, -0.01, z - 0.0012],
                                    [x0 + l + 0.01, 0.03, z + 0.0012],
                                ));
                            }
                        }
                    }
                }
                outline.extend([
                    [neck - 0.01, m + 0.003],
                    [x0 + l * 0.3, m + handle_w * 0.5],
                    [x0 + 0.004, m + handle_w * 0.4],
                    [x0, m],
                ]);
                let mut solid = flat(outline, thick);
                if let Some(bowl) = bowl {
                    solid = solid.union(bowl);
                }
                for cutter in cutters {
                    solid = solid.subtract(cutter);
                }
                fine_parts.push(
                    Element::new("piece", solid, slot)
                        .uv(UvMode::Box)
                        .collision(Collision::Bounds),
                );
                stand = cube([x0, 0.0, m - 0.004], [x0 + l, thick, m + 0.004]);
            }
        }
        let mut part = Part::builder(self.id());
        for element in fine_parts {
            part = part.element(fine(element, class));
        }
        if class.levels.len() > 2 {
            for element in light {
                part = part.element(middle(element, class));
            }
            part = part.element(coarse(
                Element::new("stand-in", stand, slot).uv(UvMode::Box),
                class,
            ));
        } else {
            part = part.element(super::from_middle(
                Element::new("stand-in", stand, slot).uv(UvMode::Box),
                class,
            ));
        }
        let tags: &[&str] = match self.ware {
            Ware::Knife | Ware::Spoon | Ware::Fork | Ware::Spork => &["cutlery"],
            _ => &["tableware"],
        };
        Ok(Thing {
            part: part.build()?,
            meta: meta(
                self,
                tags,
                [[-a * 0.5, 0.0, 0.0], [a * 0.5, u, d]],
                &[],
                request,
            ),
        })
    }
}
