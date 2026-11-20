//! Chests: `village:chest`, a boarded oak chest bound in iron, and `scifi:cargo-case`, a
//! moulded case with latches and a status strip.
//!
//! Both are a body and a lid on a hinge at the back. The lid is its own element on the
//! joint, so a game opens it, and a chest something stands on is made with `lid = fixed`
//! and gets a `lid-top` surface instead. The inside is cut out of the body with its own
//! slot, so a lifted lid shows unoiled wood or a lined well, and is a surface things can
//! be put in.
//!
//! What reads in outline at a metre is geometry: the rounded arrises, the grooves between
//! the boards, the lid's overhang and the parting line under it, corner brackets and
//! straps with their rivet heads, hinges whose knuckle sits on the hinge's axis, a lock
//! plate with a keyhole and a hasp over it, drop rings in their brackets. The grain, the
//! end grain on the lid's ends and the rust are the materials'.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a family's names are literals"
)]

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
use std::sync::Arc;

use ashlar::glam::DQuat;
use ashlar::{
    Axis, CapBevel, Collision, Element, FaceSlots, Geometry, Joint, Part, Pose, Socket,
    SocketSurface, UvMode, ValidationError,
};
use ashlar_things::{Family, ParamRange, ParamSpec, StateSpec, Thing, ThingClass, ThingRequest};

use super::{Params, coarse, cube, fine, meta, middle, rounded, rounded_rect, union};

/// The families of this module.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![Arc::new(Chest::new()), Arc::new(CargoCase::new())]
}

/// How far a lid overhangs the body.
const OVERHANG: f64 = 0.008;
/// The gap between body and lid: the parting line.
const PARTING: f64 = 0.0015;
/// The thickness of the boards, which the inside is cut back to.
const WALL: f64 = 0.018;
/// Iron plate.
const PLATE: f64 = 0.0025;
/// How far a dropped ring and its bracket stand off an end.
const HANDLE_REACH: f64 = 0.018;

/// `village:chest`: a boarded oak chest with a flat or domed lid, iron at its corners or
/// bound with straps, rings at its ends.
pub struct Chest {
    class: ThingClass,
}

impl Chest {
    /// The family.
    #[must_use]
    pub fn new() -> Self {
        Self {
            class: ThingClass::furniture(),
        }
    }
}

impl Default for Chest {
    fn default() -> Self {
        Self::new()
    }
}

const CHEST_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.6, 1.2]),
        doc: "end to end, metres",
    },
    ParamSpec {
        name: "depth",
        range: ParamRange::Float([0.38, 0.65]),
        doc: "back to front, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.38, 0.65]),
        doc: "floor to the top of the lid, metres",
    },
    ParamSpec {
        name: "lid",
        range: ParamRange::Choice(&["flat", "domed"]),
        doc: "a flat lid 60 % of the time",
    },
    ParamSpec {
        name: "planks",
        range: ParamRange::Int([3, 6]),
        doc: "boards up each face",
    },
    ParamSpec {
        name: "iron",
        range: ParamRange::Choice(&["none", "corners", "bound"]),
        doc: "no ironwork, corner brackets, or brackets and straps",
    },
    ParamSpec {
        name: "handles",
        range: ParamRange::Bool,
        doc: "drop rings at the ends; drawn true over 0.8 m wide",
    },
    ParamSpec {
        name: "feet",
        range: ParamRange::Bool,
        doc: "four block feet",
    },
];

const CHEST_STATES: &[StateSpec] = &[
    StateSpec {
        name: "lid",
        values: &["hinged", "fixed"],
        default: "hinged",
    },
    StateSpec {
        name: "open",
        values: &[],
        default: "0",
    },
];

/// A chest's resolved shape.
#[derive(Clone, Copy, Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent choices of one chest"
)]
struct ChestShape {
    width: f64,
    depth: f64,
    height: f64,
    domed: bool,
    planks: u32,
    iron: Iron,
    handles: bool,
    feet: bool,
    hinged: bool,
    open: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Iron {
    None,
    Corners,
    Bound,
}

impl ChestShape {
    fn of(request: &ThingRequest, params: &Params) -> Self {
        let set = |name: &str| request.params.contains_key(name);
        let width = params.float("width");
        let domed = if set("lid") {
            params.choice("lid") == "domed"
        } else {
            request.stream("lid").unit() >= 0.6
        };
        let height = params.float("height");
        let planks = if set("planks") {
            u32::try_from(params.int("planks")).unwrap_or(4)
        } else {
            // About one board for every 11 cm of height.
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "3 to 6"
            )]
            let boards = (height / 0.11).round().clamp(3.0, 6.0) as u32;
            boards
        };
        let iron = match params.choice("iron") {
            "none" => Iron::None,
            "corners" => Iron::Corners,
            _ => Iron::Bound,
        };
        let handles = if set("handles") {
            params.flag("handles")
        } else {
            width > 0.8
        };
        let hinged = request.state.get("lid").is_none_or(|s| s == "hinged");
        let open = request
            .state
            .get("open")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
            .clamp(0.0, 1.9);
        Self {
            width,
            depth: params.float("depth"),
            height,
            domed,
            planks,
            iron,
            handles,
            feet: params.flag("feet"),
            hinged,
            open,
        }
    }

    fn footprint(&self) -> [f64; 3] {
        [self.width, self.height, self.depth]
    }

    /// How far the body stands in from each end: the overhang, or room for the rings.
    fn end_inset(&self) -> f64 {
        if self.handles { HANDLE_REACH } else { OVERHANG }
    }

    /// The body's box, inside the overhang.
    fn body(&self) -> ([f64; 3], [f64; 3]) {
        let x = self.width * 0.5 - self.end_inset();
        // A strap round the bottom stands under the body, so the body stands on it.
        let foot = if self.feet {
            0.045
        } else if self.iron == Iron::Bound {
            PLATE
        } else {
            0.0
        };
        (
            [-x, foot, OVERHANG],
            [x, self.lid_bottom() - PARTING, self.depth - OVERHANG],
        )
    }

    /// The lid's thickness at its edge, and its rise over that when domed.
    fn lid(&self) -> (f64, f64) {
        if self.domed {
            (0.035, (self.depth * 0.22).min(self.height * 0.3))
        } else {
            (0.032, 0.0)
        }
    }

    fn lid_bottom(&self) -> f64 {
        let (edge, rise) = self.lid();
        self.height - edge - rise
    }
}

/// A rivet head: a dome 7 mm across, 8 segments round, its base at `at` on a face whose
/// outward normal is `normal`.
fn rivet(at: [f64; 3], normal: Axis, sign: f64) -> Geometry {
    let r = 0.0035;
    // A meridian from the axis below the face out to the rim and over the dome to the
    // axis again, sunk half a millimetre so the head sits on its plate.
    let mut profile = vec![[0.0, -0.0005], [r, -0.0005]];
    for k in 0..=4 {
        let a = FRAC_PI_2 * f64::from(k) / 4.0;
        profile.push([r * a.cos(), r * 0.75 * a.sin()]);
    }
    profile.dedup();
    profile.pop();
    profile.push([0.0, r * 0.75]);
    // A revolve stands on +Y; lay its axis along the face's normal.
    let turn = match (normal, sign > 0.0) {
        (Axis::X, true) => DQuat::from_rotation_z(-FRAC_PI_2),
        (Axis::X, false) => DQuat::from_rotation_z(FRAC_PI_2),
        (Axis::Z, true) => DQuat::from_rotation_x(FRAC_PI_2),
        (Axis::Z, false) => DQuat::from_rotation_x(-FRAC_PI_2),
        (Axis::Y, true) => DQuat::IDENTITY,
        (Axis::Y, false) => DQuat::from_rotation_x(PI),
    };
    Geometry::revolve(profile, 8).placed(Pose::at(at).rotated(turn))
}

/// V-grooves between the boards: a square bar turned 45 degrees along each face at each
/// joint, 3 mm across and half that deep, past the ends so each meets the next.
fn grooves(min: [f64; 3], max: [f64; 3], planks: u32) -> Option<Geometry> {
    let half = 0.0015 * std::f64::consts::SQRT_2 * 0.5 * 2.0;
    let mut bars = Vec::new();
    let height = max[1] - min[1];
    for k in 1..planks {
        let y = min[1] + height * f64::from(k) / f64::from(planks);
        // Along X, on the front and back faces.
        for z in [min[2], max[2]] {
            bars.push(
                Geometry::cuboid([max[0] - min[0] + 0.02, half, half]).placed(
                    Pose::at([min[0] - 0.01, y, z])
                        .rotated(DQuat::from_rotation_x(FRAC_PI_4))
                        .compose(Pose::at([0.0, -half * 0.5, -half * 0.5])),
                ),
            );
        }
        // Along Z, on the ends.
        for x in [min[0], max[0]] {
            bars.push(
                Geometry::cuboid([half, half, max[2] - min[2] + 0.02]).placed(
                    Pose::at([x, y, min[2] - 0.01])
                        .rotated(DQuat::from_rotation_z(FRAC_PI_4))
                        .compose(Pose::at([-half * 0.5, -half * 0.5, 0.0])),
                ),
            );
        }
    }
    union(bars)
}

/// A strap's path round the body at `x`: up the back from the bottom, over nothing (the
/// lid has its own), so down the front: back face, round the bottom, up the front, each
/// `off` out from the face, its corners rounded.
fn strap_path(x: f64, min: [f64; 3], max: [f64; 3], off: f64, top: f64) -> Vec<[f64; 3]> {
    let r = 0.012;
    let (z0, z1) = (min[2] - off, max[2] + off);
    let y0 = min[1] - off;
    let mut path = vec![[x, top, z0]];
    for k in 0..=3 {
        let a = PI + FRAC_PI_2 * f64::from(k) / 3.0;
        path.push([x, y0 + r + r * a.sin(), z0 + r + r * a.cos()]);
    }
    for k in 0..=3 {
        let a = 1.5 * PI + FRAC_PI_2 * f64::from(k) / 3.0;
        path.push([x, y0 + r + r * a.sin(), z1 - r + r * a.cos()]);
    }
    path.push([x, top, z1]);
    path.dedup();
    path
}

/// A drop ring hanging in a bracket on an end at `side` (`-1` or `1`), its bracket on the
/// face `x`.
fn ring(side: f64, x: f64, y: f64, z: f64) -> Geometry {
    let r = 0.032;
    let wire = 0.006;
    // The ring hangs flat against the end, in the YZ plane, a wire's width off the face.
    let path: Vec<[f64; 3]> = (0..16)
        .map(|k| {
            let a = TAU * f64::from(k) / 16.0;
            [
                x + side * (wire + 0.002),
                y - r + r * a.cos(),
                z + r * a.sin(),
            ]
        })
        .collect();
    let section: Vec<[f64; 2]> = (0..8)
        .map(|k| {
            let a = TAU * f64::from(k) / 8.0;
            [wire * 0.5 * a.cos(), wire * 0.5 * a.sin()]
        })
        .collect();
    let hoop = Geometry::sweep_closed(section, path);
    // The bracket: a staple through the ring's top, from the face out.
    let staple = rounded(
        [x.min(x + side * (wire * 1.6 + 0.004)), y - 0.008, z - 0.012],
        [x.max(x + side * (wire * 1.6 + 0.004)), y + 0.008, z + 0.012],
        0.002,
        1,
    );
    let plate = rounded(
        [x.min(x + side * 0.004), y - 0.03, z - 0.022],
        [x.max(x + side * 0.004), y + 0.03, z + 0.022],
        0.0015,
        1,
    );
    Geometry::union_all([hoop, staple, plate])
}

impl Family for Chest {
    fn id(&self) -> &str {
        "village:chest"
    }

    fn kind(&self) -> &str {
        "chest"
    }

    fn class(&self) -> &ThingClass {
        &self.class
    }

    fn params(&self) -> &[ParamSpec] {
        CHEST_PARAMS
    }

    fn states(&self) -> &[StateSpec] {
        CHEST_STATES
    }

    fn variants(&self) -> u32 {
        4
    }

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        ChestShape::of(request, &Params::lenient(request, CHEST_PARAMS, self.id())).footprint()
    }

    #[allow(
        clippy::too_many_lines,
        reason = "body, lid, ironwork and three levels"
    )]
    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, CHEST_PARAMS, self.id())?;
        let shape = ChestShape::of(request, &params);
        let class = &self.class;
        let (min, max) = shape.body();
        let (lid_edge, rise) = shape.lid();
        let lid_y = shape.lid_bottom();
        let [w, h, d] = shape.footprint();

        // The body: rounded, its inside cut out to the boards' thickness, grooved between
        // its boards.
        let inside = cube(
            [min[0] + WALL, min[1] + WALL, min[2] + WALL],
            [max[0] - WALL, max[1] + 0.01, max[2] - WALL],
        )
        .cut_material("furniture_inner");
        let mut body = rounded(min, max, 0.003, 2).subtract(inside.clone());
        if let Some(cutter) = grooves(min, max, shape.planks) {
            body = body.subtract(cutter);
        }
        if shape.feet {
            let feet: Vec<Geometry> = [
                (min[0], min[2]),
                (max[0] - 0.07, min[2]),
                (min[0], max[2] - 0.07),
                (max[0] - 0.07, max[2] - 0.07),
            ]
            .into_iter()
            .map(|(x, z)| rounded([x, 0.0, z], [x + 0.07, min[1] + 0.004, z + 0.07], 0.004, 2))
            .collect();
            body = union(std::iter::once(body).chain(feet)).expect("a body");
        }

        // The lid: a slab overhanging the body, or a barrel vault, its board ends in end
        // grain.
        // The lid stands flush with the body's back, where the hinges are, and over it at
        // the ends and the front, 3 mm short of the front so the hasp stays inside.
        let lid_front = d - 0.003;
        let lid_min = [
            -w * 0.5
                + if shape.handles {
                    HANDLE_REACH - OVERHANG
                } else {
                    0.0
                },
            lid_y,
            min[2],
        ];
        // The hinges' straps, and any bands, lie over a hinged flat lid, so the lid stops a
        // plate short of the footprint's top.
        let strapped = shape.hinged && !shape.domed;
        let lid_top = if strapped { h - PLATE + 0.0005 } else { h };
        let lid_max = [-lid_min[0], lid_top, lid_front];
        let lid_solid = |segments: u32| -> Geometry {
            if shape.domed {
                // A section across the depth: straight sides `lid_edge` tall, then an arc of
                // `rise` over the middle.
                let (zb, zf) = (lid_min[2], lid_max[2]);
                let mut section = vec![[zf, 0.0], [zf, lid_edge]];
                let n = 6 * segments;
                for k in 1..n {
                    let s = f64::from(k) / f64::from(n);
                    let z = zf - (zf - zb) * s;
                    section.push([z, lid_edge + rise * (PI * s).sin()]);
                }
                section.push([zb, lid_edge]);
                section.push([zb, 0.0]);
                // Extruded up its own Y, turned so that runs along +X and the section's
                // first axis is Z and its second Y.
                let turn = DQuat::from_mat3(&ashlar::glam::DMat3::from_cols(
                    ashlar::glam::DVec3::Z,
                    ashlar::glam::DVec3::X,
                    ashlar::glam::DVec3::Y,
                ));
                let length = lid_max[0] - lid_min[0];
                Geometry::extrude(section, length)
                    .with_cap_bevel(CapBevel::fillet(0.004, segments.max(1)))
                    .placed(Pose::at([lid_min[0], lid_y, 0.0]).rotated(turn))
            } else {
                rounded(lid_min, lid_max, 0.004, segments)
            }
        };
        let lid_grooves = if shape.domed {
            None
        } else {
            // Boards across the lid's top, along X.
            let boards = (d / 0.16).round().max(2.0);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "two to four"
            )]
            let boards = boards as u32;
            let half = 0.0015 * std::f64::consts::SQRT_2;
            union((1..boards).map(|k| {
                let z = lid_min[2] + (lid_max[2] - lid_min[2]) * f64::from(k) / f64::from(boards);
                Geometry::cuboid([w + 0.02, half, half]).placed(
                    Pose::at([-w * 0.5 - 0.01, lid_top, z])
                        .rotated(DQuat::from_rotation_x(FRAC_PI_4))
                        .compose(Pose::at([0.0, -half * 0.5, -half * 0.5])),
                )
            }))
        };
        let mut lid = lid_solid(2);
        if let Some(cutter) = lid_grooves {
            lid = lid.subtract(cutter);
        }

        // Ironwork on the body and on the lid.
        let mut iron = Vec::new();
        let mut lid_iron = Vec::new();
        let mut rivets = 0;
        let mut rivet_at = |list: &mut Vec<Geometry>, at: [f64; 3], normal: Axis, sign: f64| {
            if rivets < 40 {
                list.push(rivet(at, normal, sign));
                rivets += 1;
            }
        };
        if shape.iron != Iron::None {
            // An L of plate round each vertical corner, at its foot and its head.
            let leg = 0.06;
            let tall = 0.07;
            for (x, sx) in [(min[0], -1.0), (max[0], 1.0)] {
                for (z, sz) in [(min[2], -1.0), (max[2], 1.0)] {
                    for (y0, y1) in [
                        (min[1] + 0.006, min[1] + 0.006 + tall),
                        (max[1] - 0.006 - tall, max[1] - 0.006),
                    ] {
                        let along_x = rounded(
                            [x.min(x - sx * leg), y0, z.min(z + sz * PLATE)],
                            [x.max(x - sx * leg), y1, z.max(z + sz * PLATE)],
                            0.001,
                            1,
                        );
                        let along_z = rounded(
                            [x.min(x + sx * PLATE), y0, z.min(z - sz * leg)],
                            [x.max(x + sx * PLATE), y1, z.max(z - sz * leg)],
                            0.001,
                            1,
                        );
                        // The two legs and the corner they share.
                        let corner = rounded(
                            [x.min(x + sx * PLATE), y0, z.min(z + sz * PLATE)],
                            [x.max(x + sx * PLATE), y1, z.max(z + sz * PLATE)],
                            0.001,
                            1,
                        );
                        iron.push(Geometry::union_all([along_x, along_z, corner]));
                        let ym = (y0 + y1) * 0.5;
                        rivet_at(
                            &mut iron,
                            [x - sx * leg * 0.6, ym, z + sz * PLATE],
                            Axis::Z,
                            sz,
                        );
                        rivet_at(
                            &mut iron,
                            [x + sx * PLATE, ym, z - sz * leg * 0.6],
                            Axis::X,
                            sx,
                        );
                    }
                }
            }
        }
        let strap_xs: Vec<f64> = if shape.iron == Iron::Bound {
            let inset = (max[0] - min[0]) * 0.22;
            vec![min[0] + inset, max[0] - inset]
        } else {
            Vec::new()
        };
        let strap_w = 0.04;
        for &x in &strap_xs {
            let section = rounded_rect(
                [-PLATE * 0.5, PLATE * 0.5],
                [-strap_w * 0.5, strap_w * 0.5],
                0.001,
                1,
            );
            // The section's x points out of the body along the path's left; turn it so the
            // plate lies flat on the faces.
            let section: Vec<[f64; 2]> = section.into_iter().map(|[a, b]| [b, a]).collect();
            let path = strap_path(x, min, max, PLATE * 0.5, max[1] - 0.004);
            iron.push(Geometry::sweep(section, path));
            // Rivets every nine centimetres up the front and the back.
            let mut y = min[1] + 0.05;
            while y < max[1] - 0.03 {
                rivet_at(&mut iron, [x, y, max[2] + PLATE], Axis::Z, 1.0);
                rivet_at(&mut iron, [x, y, min[2] - PLATE], Axis::Z, -1.0);
                y += 0.09;
            }
            // Over the lid, back to front, on its top.
            if !shape.domed && shape.hinged {
                lid_iron.push(rounded(
                    [x - strap_w * 0.5, lid_top - 0.0005, lid_min[2] - PLATE],
                    [
                        x + strap_w * 0.5,
                        lid_top + PLATE - 0.0005,
                        lid_front + PLATE - 0.0005,
                    ],
                    0.001,
                    1,
                ));
                lid_iron.push(rounded(
                    [x - strap_w * 0.5, lid_y + 0.004, lid_front - 0.0005],
                    [x + strap_w * 0.5, lid_top, lid_front + PLATE - 0.0005],
                    0.001,
                    1,
                ));
            }
        }

        // Hinges at the back: a strap on the lid, a plate on the body, the knuckle on the
        // hinge's axis.
        let axis_y = lid_y - PARTING * 0.5;
        let hinge_xs = [
            min[0] + (max[0] - min[0]) * 0.18,
            max[0] - (max[0] - min[0]) * 0.18,
        ];
        let mut hinges = Vec::new();
        for x in hinge_xs {
            hinges.push(rounded(
                [x - 0.025, axis_y - 0.09, min[2] - PLATE],
                [x + 0.025, axis_y - 0.006, min[2] + 0.0005],
                0.0012,
                1,
            ));
            hinges.push(
                Geometry::cylinder(0.005, 0.05, 16).placed(
                    Pose::at([x - 0.025, axis_y, min[2] - 0.003])
                        .rotated(DQuat::from_rotation_z(-FRAC_PI_2)),
                ),
            );
            lid_iron.push(rounded(
                [x - 0.02, lid_y + 0.004, min[2] - PLATE],
                [x + 0.02, lid_y + lid_edge - 0.004, min[2] + 0.0005],
                0.0012,
                1,
            ));
            if !shape.domed && shape.hinged {
                lid_iron.push(rounded(
                    [x - 0.02, lid_top - 0.0005, min[2] - PLATE],
                    [
                        x + 0.02,
                        lid_top + PLATE - 0.0005,
                        min[2] + (lid_front - min[2]) * 0.4,
                    ],
                    0.0012,
                    1,
                ));
            }
        }

        // The lock: a plate with a keyhole on the front, a hasp from the lid over it.
        let lock_top = max[1] - 0.012;
        let keyhole = Geometry::cylinder(0.004, 0.02, 12)
            .placed(
                Pose::at([0.0, lock_top - 0.05, max[2] - 0.005])
                    .rotated(DQuat::from_rotation_x(FRAC_PI_2)),
            )
            .union(cube(
                [-0.0018, lock_top - 0.068, max[2] - 0.005],
                [0.0018, lock_top - 0.05, max[2] + 0.01],
            ));
        let lock = rounded(
            [-0.04, lock_top - 0.09, max[2] - 0.0005],
            [0.04, lock_top, max[2] + PLATE + 0.001],
            0.0015,
            2,
        )
        .subtract(keyhole);
        let hasp = rounded(
            [-0.014, lock_top - 0.04, lid_front - 0.0005],
            [0.014, lid_y + lid_edge * 0.6, lid_front + PLATE],
            0.0015,
            1,
        );
        lid_iron.push(hasp);

        let mut metal = vec![lock];
        metal.extend(iron);
        metal.extend(hinges);
        if shape.handles {
            let y = (min[1] + max[1]) * 0.5 + (max[1] - min[1]) * 0.18;
            let z = (min[2] + max[2]) * 0.5;
            metal.push(ring(-1.0, min[0], y, z));
            metal.push(ring(1.0, max[0], y, z));
        }

        let open = if shape.hinged { shape.open } else { 0.0 };
        let joint = Joint::hinge(
            "lid",
            Pose::at([0.0, axis_y, min[2] - 0.003]).rotated(DQuat::from_rotation_y(PI)),
            Axis::X,
            [0.0, 1.9],
        )
        .starting_at(open);
        let on_lid = |element: Element| {
            if shape.hinged {
                element.on_joint("lid")
            } else {
                element
            }
        };
        let lid_faces = FaceSlots::new().left("end_grain").right("end_grain");

        let mut part = Part::builder("village:chest");
        if shape.hinged {
            part = part.joint(joint);
        }
        part = part
            .element(fine(
                Element::new("chest_body", body, "furniture")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
                class,
            ))
            // What is on the joint is drawn at every level, coarsening as the ladder
            // coarsens it: an element that moves at run time stands in for nothing.
            .element(on_lid(
                Element::new("lid", lid, "furniture")
                    .uv(UvMode::Box)
                    .face_slots(lid_faces)
                    .collision(Collision::Bounds),
            ))
            .element(fine(
                Element::new("iron", union(metal).expect("a lock at least"), "iron")
                    .uv(UvMode::Box),
                class,
            ));
        if let Some(lid_metal) = union(lid_iron) {
            part = part.element(on_lid(
                Element::new("lid_iron", lid_metal, "iron").uv(UvMode::Box),
            ));
        }
        // Level 1: no grooves and no rivets, fillets in one step, straps as plates.
        let mut light_metal = vec![cube(
            [-0.04, lock_top - 0.09, max[2] - 0.0005],
            [0.04, lock_top, max[2] + PLATE + 0.001],
        )];
        for &x in &strap_xs {
            light_metal.push(cube(
                [x - strap_w * 0.5, min[1], max[2] - 0.0005],
                [x + strap_w * 0.5, max[1] - 0.004, max[2] + PLATE],
            ));
            light_metal.push(cube(
                [x - strap_w * 0.5, min[1], min[2] - PLATE],
                [x + strap_w * 0.5, max[1] - 0.004, min[2] + 0.0005],
            ));
        }
        part = part
            .element(middle(
                Element::new(
                    "chest_body-light",
                    rounded(min, max, 0.003, 1).subtract(inside),
                    "furniture",
                )
                .uv(UvMode::Box),
                class,
            ))
            .element(middle(
                Element::new("iron-light", union(light_metal).expect("a lock"), "iron")
                    .uv(UvMode::Box),
                class,
            ));
        // Level 2: a body and a lid.
        part = part.element(coarse(
            Element::new("stand-in", cube(min, max), "furniture").uv(UvMode::Box),
            class,
        ));
        // Inside: the floor of the well.
        let well = [max[0] - min[0] - 2.0 * WALL, max[2] - min[2] - 2.0 * WALL];
        part = part.socket(Socket::surface(
            "inside",
            Pose::at([0.0, min[1] + WALL, (min[2] + max[2]) * 0.5]),
            SocketSurface::new(well)
                .clear(max[1] - min[1] - WALL - 0.01)
                .holding(["any"]),
        ));
        let mut holds = vec!["inside"];
        if !shape.hinged && !shape.domed {
            part = part.socket(Socket::surface(
                "lid-top",
                Pose::at([0.0, h, (lid_min[2] + lid_max[2]) * 0.5]),
                SocketSurface::new([
                    lid_max[0] - lid_min[0] - 0.08,
                    lid_max[2] - lid_min[2] - 0.08,
                ]),
            ));
            holds.push("lid-top");
        }
        Ok(Thing {
            part: part.build()?,
            meta: meta(
                self,
                &["container", "wood"],
                [[-w * 0.5, 0.0, 0.0], [w * 0.5, h, d]],
                &holds,
                request,
            ),
        })
    }
}

/// `scifi:cargo-case`: a moulded cargo case with stiffening ribs, rubber corner bumpers,
/// latches, handles at its ends and a status strip in its front.
pub struct CargoCase {
    class: ThingClass,
}

impl CargoCase {
    /// The family.
    #[must_use]
    pub fn new() -> Self {
        Self {
            class: ThingClass::furniture(),
        }
    }
}

impl Default for CargoCase {
    fn default() -> Self {
        Self::new()
    }
}

const CASE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.5, 1.2]),
        doc: "end to end, metres",
    },
    ParamSpec {
        name: "depth",
        range: ParamRange::Float([0.35, 0.6]),
        doc: "back to front, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.25, 0.6]),
        doc: "floor to lid top, metres",
    },
    ParamSpec {
        name: "ribs",
        range: ParamRange::Int([0, 4]),
        doc: "stiffening ribs round the body",
    },
    ParamSpec {
        name: "latches",
        range: ParamRange::Int([2, 4]),
        doc: "latches along the front",
    },
    ParamSpec {
        name: "handles",
        range: ParamRange::Choice(&["recessed", "folding"]),
        doc: "how it is carried",
    },
];

const CASE_STATES: &[StateSpec] = &[
    StateSpec {
        name: "lid",
        values: &["hinged", "fixed"],
        default: "hinged",
    },
    StateSpec {
        name: "open",
        values: &[],
        default: "0",
    },
    StateSpec {
        name: "status",
        values: &["locked", "unlocked"],
        default: "locked",
    },
];

/// How far bumpers and handles stand off the body.
const CASE_REACH: f64 = 0.03;

impl Family for CargoCase {
    fn id(&self) -> &str {
        "scifi:cargo-case"
    }

    fn kind(&self) -> &str {
        "chest"
    }

    fn class(&self) -> &ThingClass {
        &self.class
    }

    fn params(&self) -> &[ParamSpec] {
        CASE_PARAMS
    }

    fn states(&self) -> &[StateSpec] {
        CASE_STATES
    }

    fn variants(&self) -> u32 {
        4
    }

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, CASE_PARAMS, self.id());
        [
            params.float("width"),
            params.float("height"),
            params.float("depth"),
        ]
    }

    #[allow(
        clippy::too_many_lines,
        reason = "body, lid, bumpers, latches and three levels"
    )]
    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, CASE_PARAMS, self.id())?;
        let [w, h, d] = self.footprint(request);
        let class = &self.class;
        let ribs = u32::try_from(params.int("ribs")).unwrap_or(0);
        let latches = u32::try_from(params.int("latches")).unwrap_or(2);
        let folding = params.choice("handles") == "folding";
        let hinged = request.state.get("lid").is_none_or(|s| s == "hinged");
        let locked = request.state.get("status").is_none_or(|s| s == "locked");
        let open = request
            .state
            .get("open")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
            .clamp(0.0, 1.75);
        let reach = CASE_REACH;
        let rib = 0.006;
        let body_min = [-w * 0.5 + reach, 0.012, reach * 0.5];
        let split = h * 0.68;
        let body_max = [w * 0.5 - reach, split - 0.002, d - reach * 0.5];
        let lid_min = [body_min[0], split, body_min[2]];
        let lid_max = [body_max[0], h - 0.004, body_max[2]];
        let radius = 0.012;
        let well = cube(
            [
                body_min[0] + 0.012,
                body_min[1] + 0.012,
                body_min[2] + 0.012,
            ],
            [body_max[0] - 0.012, body_max[1] + 0.01, body_max[2] - 0.012],
        )
        .cut_material("rubber");
        // The body: rounded, ribs round it standing proud, a strip panel inset in the front.
        let strip_w = 0.09_f64.min((body_max[0] - body_min[0]) * 0.3);
        let strip_y = body_max[1] - 0.05;
        let strip_recess = cube(
            [
                -strip_w * 0.5 - 0.002,
                strip_y - 0.005,
                body_max[2] - 0.0015,
            ],
            [strip_w * 0.5 + 0.002, strip_y + 0.005, body_max[2] + 0.01],
        );
        let label_recess = cube(
            [body_min[0] + 0.05, body_min[1] + 0.05, body_max[2] - 0.001],
            [
                body_min[0] + 0.05 + (body_max[0] - body_min[0]) * 0.28,
                body_min[1] + 0.05 + (body_max[1] - body_min[1]) * 0.35,
                body_max[2] + 0.01,
            ],
        );
        let mut body = rounded(body_min, body_max, radius, 3)
            .subtract(well.clone())
            .subtract(strip_recess)
            .subtract(label_recess);
        // Ribs: bands round the back and the ends, clear of the handles, standing proud.
        let mut rib_solids = Vec::new();
        let hy = (body_min[1] + body_max[1]) * 0.5 + 0.03;
        for k in 0..ribs {
            let y = body_min[1]
                + (body_max[1] - body_min[1]) * (f64::from(k) + 1.0) / (f64::from(ribs) + 1.0);
            if (y - hy).abs() < 0.05 {
                continue;
            }
            // One solid round the back and both ends; its front face is inside the body.
            rib_solids.push(rounded(
                [body_min[0] - rib, y - 0.008, body_min[2] - rib],
                [body_max[0] + rib, y + 0.008, body_max[2] - 0.03],
                0.003,
                2,
            ));
        }
        if let Some(extra) = union(rib_solids) {
            body = body.union(extra);
        }
        // Recessed handles: a pocket in each end with a grip bar over it; folding handles:
        // a bar on two pivots standing off each end.
        let mut grips = Vec::new();
        let hz = (body_min[2] + body_max[2]) * 0.5;
        for (x, side) in [(body_min[0], -1.0), (body_max[0], 1.0)] {
            if folding {
                for dz in [-0.055, 0.055] {
                    grips.push(rounded(
                        [x.min(x + side * 0.024), hy - 0.012, hz + dz - 0.008],
                        [x.max(x + side * 0.024), hy + 0.012, hz + dz + 0.008],
                        0.003,
                        2,
                    ));
                }
                grips.push(
                    Geometry::cylinder(0.008, 0.13, 16).placed(
                        Pose::at([x + side * 0.02, hy, hz - 0.065])
                            .rotated(DQuat::from_rotation_x(FRAC_PI_2)),
                    ),
                );
            } else {
                let (lo, hi) = if side > 0.0 {
                    (x - 0.03, x + 0.01)
                } else {
                    (x - 0.01, x + 0.03)
                };
                body = body.subtract(rounded(
                    [lo, hy - 0.03, hz - 0.07],
                    [hi, hy + 0.03, hz + 0.07],
                    0.008,
                    2,
                ));
                grips.push(
                    Geometry::cylinder(0.007, 0.12, 16).placed(
                        Pose::at([x - side * 0.012, hy + 0.012, hz - 0.06])
                            .rotated(DQuat::from_rotation_x(FRAC_PI_2)),
                    ),
                );
            }
        }
        // Bumpers: rubber blocks on the eight corners of body and lid.
        let mut bumpers = Vec::new();
        for x in [-w * 0.5, w * 0.5 - 0.05] {
            for z in [0.0, d - 0.05] {
                bumpers.push(rounded([x, 0.0, z], [x + 0.05, 0.06, z + 0.05], 0.01, 2));
            }
        }
        let mut lid_bumpers = Vec::new();
        for x in [-w * 0.5, w * 0.5 - 0.05] {
            for z in [0.0, d - 0.05] {
                lid_bumpers.push(rounded([x, h - 0.05, z], [x + 0.05, h, z + 0.05], 0.01, 2));
            }
        }
        // The lid, with two stacking recesses in its top.
        let mut lid = rounded(lid_min, lid_max, radius, 3);
        let pad = [
            (body_max[0] - body_min[0]) * 0.3,
            (body_max[2] - body_min[2]) * 0.6,
        ];
        for side in [-1.0, 1.0] {
            let cx = side * (body_max[0] - body_min[0]) * 0.22;
            lid = lid.subtract(rounded(
                [
                    cx - pad[0] * 0.5,
                    lid_max[1] - 0.004,
                    (lid_min[2] + lid_max[2]) * 0.5 - pad[1] * 0.5,
                ],
                [
                    cx + pad[0] * 0.5,
                    lid_max[1] + 0.02,
                    (lid_min[2] + lid_max[2]) * 0.5 + pad[1] * 0.5,
                ],
                0.01,
                2,
            ));
        }
        // Latches: a hook on the body, a lever on the lid.
        let mut hooks = Vec::new();
        let mut levers = Vec::new();
        for k in 0..latches {
            let x = body_min[0]
                + (body_max[0] - body_min[0]) * (f64::from(k) + 0.5) / f64::from(latches);
            hooks.push(rounded(
                [x - 0.018, split - 0.03, body_max[2] - 0.001],
                [x + 0.018, split - 0.004, body_max[2] + 0.008],
                0.002,
                2,
            ));
            levers.push(rounded(
                [x - 0.016, split - 0.022, body_max[2] + 0.006],
                [x + 0.016, split + 0.03, body_max[2] + 0.013],
                0.003,
                2,
            ));
        }
        let strip = cube(
            [-strip_w * 0.5, strip_y - 0.003, body_max[2] - 0.0025],
            [strip_w * 0.5, strip_y + 0.003, body_max[2] - 0.0006],
        );
        let label = cube(
            [
                body_min[0] + 0.052,
                body_min[1] + 0.052,
                body_max[2] - 0.0015,
            ],
            [
                body_min[0] + 0.048 + (body_max[0] - body_min[0]) * 0.28,
                body_min[1] + 0.048 + (body_max[1] - body_min[1]) * 0.35,
                body_max[2] - 0.0004,
            ],
        );
        let axis_y = split - 0.001;
        let joint = Joint::hinge(
            "lid",
            Pose::at([0.0, axis_y, body_min[2]]).rotated(DQuat::from_rotation_y(PI)),
            Axis::X,
            [0.0, 1.75],
        )
        .starting_at(open);
        let on_lid = |element: Element| {
            if hinged {
                element.on_joint("lid")
            } else {
                element
            }
        };
        let status = if locked { "status_red" } else { "status_green" };
        let mut part = Part::builder("scifi:cargo-case");
        if hinged {
            part = part.joint(joint);
        }
        part = part
            .element(fine(
                Element::new(
                    "case_body",
                    union(std::iter::once(body).chain(grips)).expect("a body"),
                    "case",
                )
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
                class,
            ))
            .element(on_lid(
                Element::new("case_lid", lid, "case")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
            ))
            .element(fine(
                Element::new("bumpers", union(bumpers).expect("bumpers"), "rubber").uv(UvMode::Box),
                class,
            ))
            .element(on_lid(
                Element::new(
                    "lid_bumpers",
                    union(lid_bumpers).expect("bumpers"),
                    "rubber",
                )
                .uv(UvMode::Box),
            ))
            .element(fine(
                Element::new("latches", union(hooks).expect("latches"), "anodised").uv(UvMode::Box),
                class,
            ))
            .element(on_lid(
                Element::new("levers", union(levers).expect("levers"), "anodised").uv(UvMode::Box),
            ))
            .element(fine(
                Element::new("status", strip, status).uv(UvMode::Box),
                class,
            ))
            .element(fine(
                Element::new("label", label, "label").uv(UvMode::Box),
                class,
            ));
        part = part
            .element(middle(
                Element::new(
                    "case_body-light",
                    rounded(body_min, body_max, radius, 1).subtract(well),
                    "case",
                )
                .uv(UvMode::Box),
                class,
            ))
            .element(coarse(
                Element::new(
                    "stand-in",
                    cube(
                        [body_min[0], 0.0, body_min[2]],
                        [body_max[0], body_max[1], body_max[2]],
                    ),
                    "case",
                )
                .uv(UvMode::Box),
                class,
            ));
        part = part.socket(Socket::surface(
            "inside",
            Pose::at([0.0, body_min[1] + 0.012, (body_min[2] + body_max[2]) * 0.5]),
            SocketSurface::new([
                body_max[0] - body_min[0] - 0.024,
                body_max[2] - body_min[2] - 0.024,
            ])
            .clear(body_max[1] - body_min[1] - 0.03)
            .holding(["any"]),
        ));
        let mut holds = vec!["inside"];
        if !hinged {
            part = part.socket(Socket::surface(
                "lid-top",
                Pose::at([0.0, h, d * 0.5]),
                SocketSurface::new([w - 0.12, d - 0.12]),
            ));
            holds.push("lid-top");
        }
        Ok(Thing {
            part: part.build()?,
            meta: meta(
                self,
                &["container", "polymer"],
                [[-w * 0.5, 0.0, 0.0], [w * 0.5, h, d]],
                &holds,
                request,
            ),
        })
    }
}
