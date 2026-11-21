//! Tools: the hand tools, the broom and the tool rack.
//!
//! Each family here is registered by [`super::families`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].
//!
//! A tool is drawn upright in its own frame, its head at the bottom and its handle up, its
//! flat side facing +Z: so it leans head down and hangs from the hole or grip at its top.
//! Lying flat it is turned onto its side, its length along X. Every member is a loft through
//! known stations, so the tool's extents are its stations' and the footprint is the tool's.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    clippy::too_many_lines,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a family's names are literals; a tool is drawn in one place"
)]

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use ashlar::glam::{DMat3, DQuat, DVec3};
use ashlar::{
    Element, Geometry, GridBack, LoftStation, Part, Pose, Profile2D, Socket, Spine3D, UvMode,
    ValidationError,
};
use ashlar_things::{
    Family, ParamRange, ParamSpec, REST, SplitMix64, StateSpec, Thing, ThingClass, ThingRequest,
    fnv1a,
};

use super::outdoors::{
    DETAIL, Extent, family_basics, family_struct, finish, is_merged, join, moved, states,
};
use super::{Params, coarse, cube, fine, middle, rounded};

/// Every family of this file.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![
        Arc::new(HandTool::new()),
        Arc::new(Broom::new()),
        Arc::new(ToolRack::new()),
    ]
}

/// Each slot this file's families wear, and the showcase material it is bound to.
pub const SLOTS: &[(&str, &str)] = &[("cast_iron", "showcase:cast-iron")];

/// A member through stations, each `(centre, half-size [across, up])`, its section a rounded
/// rectangle or an ellipse whose second axis leans toward `up`; and the points its extents are
/// read from.
struct Member {
    stations: Vec<([f64; 3], [f64; 2])>,
    up: [f64; 3],
}

impl Member {
    fn new(stations: Vec<([f64; 3], [f64; 2])>, up: [f64; 3]) -> Self {
        Self { stations, up }
    }

    /// Each station's frame: its forward, and the right and up its section spans.
    fn frames(&self) -> Vec<(DVec3, DVec3, DVec3)> {
        let n = self.stations.len();
        let at = |k: usize| DVec3::from_array(self.stations[k].0);
        (0..n)
            .map(|k| {
                let forward = if k == 0 {
                    at(1) - at(0)
                } else if k + 1 == n {
                    at(n - 1) - at(n - 2)
                } else {
                    at(k + 1) - at(k - 1)
                }
                .normalize_or(DVec3::Y);
                let hint = DVec3::from_array(self.up);
                let up = (hint - forward * hint.dot(forward)).normalize_or(DVec3::Z);
                let right = up.cross(forward).normalize();
                (forward, right, up)
            })
            .collect()
    }

    /// The member, each section an ellipse of `sides`; a rectangle with its arrises eased when
    /// `sides` is zero, and a plain one (a merged tool's) when it is one.
    fn geometry(&self, sides: u32) -> Geometry {
        let frames = self.frames();
        Geometry::loft(
            self.stations
                .iter()
                .zip(frames)
                .map(|((at, half), (forward, _, up))| {
                    let profile = if sides == 0 {
                        let r = (half[0].min(half[1]) * 0.45).min(0.003);
                        Profile2D::rounded_rect([half[0] * 2.0, half[1] * 2.0], r, 1)
                    } else if sides == 1 {
                        Profile2D::centered_rect([half[0] * 2.0, half[1] * 2.0])
                    } else {
                        Profile2D::ellipse(*half, sides)
                    };
                    LoftStation::frame(*at, forward.to_array(), up.to_array(), profile)
                }),
        )
    }

    /// Take the member's extents in: every station's corners.
    fn extent_into(&self, e: &mut Extent) {
        for ((at, half), (_, right, up)) in self.stations.iter().zip(self.frames()) {
            let c = DVec3::from_array(*at);
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                e.add((c + right * (sx * half[0]) + up * (sy * half[1])).to_array());
            }
        }
    }
}

/// A tool as drawn upright: its pieces, its extents, its hook and the boxes its far levels
/// draw (the first is all level 2 draws, the rest join it at level 1).
struct Drawn {
    pieces: Vec<(String, Geometry, &'static str)>,
    extent: Extent,
    hook: Option<[f64; 3]>,
    boxes: Vec<([f64; 3], [f64; 3])>,
}

impl Drawn {
    fn new() -> Self {
        Self {
            pieces: Vec::new(),
            extent: Extent::new(),
            hook: None,
            boxes: Vec::new(),
        }
    }

    /// Add a member as a piece.
    fn member(&mut self, id: &str, member: &Member, sides: u32, slot: &'static str) {
        member.extent_into(&mut self.extent);
        self.pieces
            .push((id.to_owned(), member.geometry(sides), slot));
    }

    /// Add a piece whose extents are given.
    fn piece(
        &mut self,
        id: &str,
        geometry: Geometry,
        slot: &'static str,
        lo: [f64; 3],
        hi: [f64; 3],
    ) {
        self.extent.add_box(lo, hi);
        self.pieces.push((id.to_owned(), geometry, slot));
    }
}

/// A wooden haft from `foot` up to `top` with a swell near its end, an S of `bow` metres and
/// a hole through its end for its hook; its section `[across, thick]` half-sizes.
fn haft(
    foot: f64,
    top: f64,
    half: [f64; 2],
    bow: f64,
    _merged: bool,
) -> (Member, [f64; 3], Geometry) {
    let n = 9;
    let length = top - foot;
    let stations: Vec<([f64; 3], [f64; 2])> = (0..=n)
        .map(|k| {
            let t = f64::from(k) / f64::from(n);
            let y = foot + length * t;
            let x = bow * (TAU * t).sin();
            // Narrow at the throat, swelling to a knob over the last tenth.
            let swell = if t > 0.86 {
                1.25 - (t - 0.93).abs() * 3.0
            } else {
                1.0 - 0.12 * (PI * t).sin()
            };
            ([x, y, 0.0], [half[0] * swell, half[1] * swell.min(1.1)])
        })
        .collect();
    let hook_y = top - 0.03;
    let hook = [bow * (TAU * (hook_y - foot) / length).sin(), hook_y, 0.0];
    let hole = Geometry::cylinder(0.0055, 0.1, 10)
        .placed(Pose::at([hook[0], hook[1], -0.05]).rotated(DQuat::from_rotation_x(FRAC_PI_2)));
    (Member::new(stations, [0.0, 0.0, 1.0]), hook, hole)
}

/// An axe or a hatchet: a head lofted from its poll through the eye to a bearded bit, on a
/// haft. `scale` sizes the head, `length` the haft.
fn axe(scale: f64, length: f64, merged: bool, wood: &'static str) -> Drawn {
    let mut d = Drawn::new();
    let s = scale;
    // The head runs along +X from its poll to its bit, its height along Y, its thickness Z.
    let head = Member::new(
        vec![
            ([-0.036 * s, 0.05 * s, 0.0], [0.016 * s, 0.03 * s]),
            ([-0.014 * s, 0.05 * s, 0.0], [0.018 * s, 0.033 * s]),
            ([0.016 * s, 0.05 * s, 0.0], [0.016 * s, 0.034 * s]),
            ([0.062 * s, 0.054 * s, 0.0], [0.007 * s, 0.04 * s]),
            ([0.118 * s, 0.062 * s, 0.0], [0.0022 * s, 0.058 * s]),
            ([0.14 * s, 0.064 * s, 0.0], [0.0007, 0.064 * s]),
        ],
        [0.0, 1.0, 0.0],
    );
    d.member("head", &head, u32::from(merged), "cast_iron");
    let (handle, hook, hole) = haft(0.02 * s, 0.02 * s + length, [0.015, 0.011], 0.006, merged);
    handle.extent_into(&mut d.extent);
    d.pieces.push((
        "haft".into(),
        handle.geometry(if merged { 6 } else { 12 }).subtract(hole),
        wood,
    ));
    d.hook = Some(hook);
    d.boxes = vec![
        ([-0.012, 0.02 * s, -0.01], [0.012, 0.02 * s + length, 0.01]),
        (
            [-0.036 * s, 0.0, -0.012 * s],
            [0.14 * s, 0.12 * s, 0.012 * s],
        ),
    ];
    d
}

/// A bow saw: a filleted bow of tube over a toothed blade.
fn saw(merged: bool, wood: &'static str) -> Result<Drawn, ValidationError> {
    let mut d = Drawn::new();
    let (half, height, t) = (0.3, 0.03, 0.001);
    let teeth = if merged { 26 } else { 50 };
    let mut outline = vec![[-half, height], [half, height]];
    for k in (0..=teeth * 2).rev() {
        let x = -half + 2.0 * half * f64::from(k) / f64::from(teeth * 2);
        let y = if k % 2 == 0 { 0.004 } else { 0.0 };
        outline.push([x, y]);
    }
    outline.dedup();
    let blade = Geometry::extrude(
        outline.iter().map(|[x, y]| [*x, -*y]).collect::<Vec<_>>(),
        t,
    )
    .placed(Pose::at([0.0, 0.0, -t * 0.5]).rotated(DQuat::from_rotation_x(FRAC_PI_2)));
    d.piece(
        "blade",
        blade,
        "cast_iron",
        [-half, 0.0, -t * 0.5],
        [half, height, t * 0.5],
    );
    let r = 0.009;
    let corners = [
        [-0.312, 0.012, 0.0],
        [-0.312, 0.12, 0.0],
        [-0.2, 0.26, 0.0],
        [0.2, 0.26, 0.0],
        [0.312, 0.12, 0.0],
        [0.312, 0.012, 0.0],
    ];
    let spine = Spine3D::filleted(corners, 0.06, if merged { 2 } else { 4 })?;
    let bow = Geometry::sweep_curve(Profile2D::circle(r, if merged { 6 } else { 8 }), spine);
    d.piece(
        "bow",
        bow,
        "cast_iron",
        [-0.312 - r, 0.012, -r],
        [0.312 + r, 0.26 + r, r],
    );
    // The handle at one end, wrapping the bow.
    let grip = Member::new(
        vec![
            ([0.312, 0.05, 0.0], [0.016, 0.016]),
            ([0.312, 0.1, 0.0], [0.018, 0.018]),
            ([0.312, 0.15, 0.0], [0.016, 0.016]),
        ],
        [0.0, 0.0, 1.0],
    );
    d.member("grip", &grip, if merged { 8 } else { 12 }, wood);
    d.hook = Some([0.0, 0.26 - r - 0.0065, 0.0]);
    d.boxes = vec![
        ([-0.31, 0.25, -0.006], [0.31, 0.27, 0.006]),
        ([-half, 0.0, -0.002], [half, height, 0.002]),
        ([-0.32, 0.01, -0.006], [-0.3, 0.25, 0.006]),
        ([0.3, 0.01, -0.006], [0.32, 0.25, 0.006]),
    ];
    Ok(d)
}

/// A sickle: a crescent blade lofted along an arc from a turned handle.
fn sickle(merged: bool, wood: &'static str) -> Drawn {
    let mut d = Drawn::new();
    let n = 12;
    // The blade leaves the handle's foot and sweeps round to its tip, thinning as it goes.
    let arc = |t: f64| {
        let a = PI * 1.05 * t;
        let (s, c) = a.sin_cos();
        [0.13 - 0.13 * c, 0.2 - 0.17 * s, 0.0]
    };
    let blade = Member::new(
        (0..=n)
            .map(|k| {
                let t = f64::from(k) / f64::from(n);
                let width = 0.016 * (1.0 - t * 0.75) + 0.002;
                (arc(t), [width, 0.0012 * (1.0 - t * 0.5)])
            })
            .collect(),
        [0.0, 0.0, 1.0],
    );
    d.member("blade", &blade, u32::from(merged), "cast_iron");
    let handle = Member::new(
        vec![
            ([0.0, 0.19, 0.0], [0.011, 0.011]),
            ([0.0, 0.215, 0.0], [0.014, 0.014]),
            ([0.0, 0.28, 0.0], [0.016, 0.016]),
            ([0.0, 0.33, 0.0], [0.014, 0.014]),
            ([0.0, 0.345, 0.0], [0.016, 0.016]),
            ([0.0, 0.352, 0.0], [0.01, 0.01]),
        ],
        [0.0, 0.0, 1.0],
    );
    handle.extent_into(&mut d.extent);
    let hole = Geometry::cylinder(0.0045, 0.1, 10)
        .placed(Pose::at([0.0, 0.335, -0.05]).rotated(DQuat::from_rotation_x(FRAC_PI_2)));
    d.pieces.push((
        "handle".into(),
        handle.geometry(if merged { 6 } else { 12 }).subtract(hole),
        wood,
    ));
    d.hook = Some([0.0, 0.335, 0.0]);
    d.boxes = vec![
        ([-0.012, 0.19, -0.012], [0.012, 0.35, 0.012]),
        ([0.0, 0.03, -0.001], [0.26, 0.2, 0.001]),
    ];
    d
}

/// A claw hammer: a head with a round face and a curved claw, on a handle.
fn hammer(merged: bool, wood: &'static str) -> Drawn {
    let mut d = Drawn::new();
    let sides = if merged { 8 } else { 16 };
    // The head lies along X at the foot of the handle.
    let cheek = rounded(
        [-0.02, 0.0, -0.012],
        [0.022, 0.036, 0.012],
        0.003,
        if merged { 1 } else { 2 },
    );
    d.piece(
        "cheek",
        cheek,
        "cast_iron",
        [-0.02, 0.0, -0.012],
        [0.022, 0.036, 0.012],
    );
    let face = Geometry::revolve(
        vec![
            [0.0, 0.0],
            [0.012, 0.0],
            [0.0135, 0.012],
            [0.0145, 0.03],
            [0.013, 0.034],
            [0.0, 0.035],
        ],
        sides,
    )
    .placed(Pose::at([0.02, 0.018, 0.0]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)));
    d.piece(
        "face",
        face,
        "cast_iron",
        [0.02, 0.018 - 0.0145, -0.0145],
        [0.055, 0.018 + 0.0145, 0.0145],
    );
    let claw = Member::new(
        vec![
            ([-0.018, 0.02, 0.0], [0.011, 0.014]),
            ([-0.045, 0.014, 0.0], [0.011, 0.0075]),
            ([-0.07, 0.004, 0.0], [0.011, 0.0035]),
            ([-0.085, -0.006, 0.0], [0.011, 0.0012]),
        ],
        [0.0, 1.0, 0.0],
    );
    d.member("claw", &claw, u32::from(merged), "cast_iron");
    let (handle, hook, hole) = haft(0.03, 0.33, [0.014, 0.01], 0.003, merged);
    handle.extent_into(&mut d.extent);
    d.pieces.push((
        "handle".into(),
        handle.geometry(if merged { 6 } else { 12 }).subtract(hole),
        wood,
    ));
    d.hook = Some(hook);
    d.boxes = vec![
        ([-0.012, 0.03, -0.009], [0.012, 0.33, 0.009]),
        ([-0.085, -0.006, -0.011], [0.05, 0.036, 0.011]),
    ];
    d
}

/// A D grip on a shaft's top at `y`: the cheeks rising from the shaft into a loop, and the
/// crossbar a hand holds. Answers the loop and where a peg goes in it.
fn d_grip(y: f64, merged: bool) -> Result<(Geometry, [f64; 3], f64), ValidationError> {
    let r = 0.011;
    let corners = [
        [0.0, y + 0.16, 0.0],
        [0.06, y + 0.16, 0.0],
        [0.03, y, 0.0],
        [-0.03, y, 0.0],
        [-0.06, y + 0.16, 0.0],
        [-0.01, y + 0.16, 0.0],
    ];
    let spine = Spine3D::filleted(corners, 0.02, if merged { 2 } else { 3 })?;
    let grip =
        Geometry::sweep_curve_closed(Profile2D::circle(r, if merged { 5 } else { 6 }), spine);
    Ok((grip, [0.0, y + 0.16 - r - 0.0065, 0.0], y + 0.16 + r))
}

/// A spade: a dished D blade with a tread, its socket, the shaft and a D grip.
fn spade(merged: bool, wood: &'static str) -> Result<Drawn, ValidationError> {
    let mut d = Drawn::new();
    let (half, tall, dish, t) = (0.095, 0.28, 0.012, 0.002);
    let (columns, rows) = if merged { (5_u32, 5_u32) } else { (9, 9) };
    let mut points = Vec::new();
    for j in 0..rows {
        let v = f64::from(j) / f64::from(rows - 1);
        let y = tall * v;
        // Rounded off over the bottom 5 cm.
        let round = ((0.05 - y).max(0.0) / 0.05).powi(2);
        let hw = half * (1.0 - 0.6 * round).sqrt();
        for i in 0..columns {
            let u = f64::from(i) / f64::from(columns - 1) * 2.0 - 1.0;
            let x = u * hw;
            points.push([x, y, dish * (1.0 - u * u)]);
        }
    }
    let blade = Geometry::grid(points, columns, GridBack::Thickness(t));
    d.piece(
        "blade",
        blade,
        "cast_iron",
        [-half - 0.001, 0.0, -t - 0.001],
        [half + 0.001, tall + 0.001, dish + t + 0.001],
    );
    let tread = rounded(
        [-half, tall - 0.004, -0.004],
        [half, tall + 0.008, dish + 0.006],
        0.002,
        1,
    );
    d.piece(
        "tread",
        tread,
        "cast_iron",
        [-half, tall - 0.004, -0.004],
        [half, tall + 0.008, dish + 0.006],
    );
    let socket = Member::new(
        vec![
            ([0.0, tall, 0.006], [0.024, 0.016]),
            ([0.0, tall + 0.12, 0.006], [0.018, 0.017]),
        ],
        [0.0, 0.0, 1.0],
    );
    d.member("socket", &socket, if merged { 8 } else { 12 }, "cast_iron");
    let shaft = Member::new(
        vec![
            ([0.0, tall + 0.1, 0.006], [0.016, 0.016]),
            ([0.0, tall + 1.0, 0.006], [0.015, 0.015]),
        ],
        [0.0, 0.0, 1.0],
    );
    d.member("shaft", &shaft, if merged { 8 } else { 12 }, wood);
    let (grip, hook, top) = d_grip(tall + 0.99, merged)?;
    d.piece(
        "grip",
        moved(grip, Pose::at([0.0, 0.0, 0.006])),
        wood,
        [-0.071, tall + 0.98, -0.006],
        [0.071, top, 0.018],
    );
    d.hook = Some([hook[0], hook[1], 0.006]);
    d.boxes = vec![
        ([-0.012, tall, -0.004], [0.012, top, 0.016]),
        ([-half, 0.0, 0.0], [half, tall, 0.01]),
    ];
    Ok(d)
}

/// A garden fork: four tines bent forward at their tips, a crossbar, a socket, the shaft and
/// a D grip.
fn fork(merged: bool, wood: &'static str) -> Result<Drawn, ValidationError> {
    let mut d = Drawn::new();
    let tall = 0.28;
    let n = 3;
    let mut tines = Vec::new();
    for x in [-0.075, -0.025, 0.025, 0.075] {
        let member = Member::new(
            (0..=n)
                .map(|k| {
                    let t = f64::from(k) / f64::from(n);
                    let y = tall * (1.0 - t);
                    let z = 0.03 * t * t;
                    (
                        [x * (1.0 - 0.06 * t), y.max(0.0), z],
                        [0.005 - 0.003 * t, 0.006 - 0.0035 * t],
                    )
                })
                .collect(),
            [0.0, 0.0, 1.0],
        );
        member.extent_into(&mut d.extent);
        tines.push(member.geometry(u32::from(merged)));
    }
    d.pieces.push(("tines".into(), join(tines), "cast_iron"));
    let bar = Member::new(
        vec![
            ([-0.085, tall - 0.006, 0.0], [0.009, 0.008]),
            ([0.0, tall + 0.012, 0.0], [0.012, 0.009]),
            ([0.085, tall - 0.006, 0.0], [0.009, 0.008]),
        ],
        [0.0, 0.0, 1.0],
    );
    d.member("bar", &bar, u32::from(merged), "cast_iron");
    let socket = Member::new(
        vec![
            ([0.0, tall, 0.0], [0.018, 0.015]),
            ([0.0, tall + 0.12, 0.0], [0.017, 0.016]),
        ],
        [0.0, 0.0, 1.0],
    );
    d.member("socket", &socket, if merged { 8 } else { 12 }, "cast_iron");
    let shaft = Member::new(
        vec![
            ([0.0, tall + 0.1, 0.0], [0.016, 0.016]),
            ([0.0, tall + 1.0, 0.0], [0.015, 0.015]),
        ],
        [0.0, 0.0, 1.0],
    );
    d.member("shaft", &shaft, if merged { 8 } else { 12 }, wood);
    let (grip, hook, top) = d_grip(tall + 0.99, merged)?;
    d.piece(
        "grip",
        grip,
        wood,
        [-0.071, tall + 0.98, -0.012],
        [0.071, top, 0.012],
    );
    d.hook = Some(hook);
    d.boxes = vec![
        ([-0.012, tall, -0.01], [0.012, top, 0.01]),
        ([-0.08, 0.0, 0.0], [0.08, tall, 0.012]),
    ];
    Ok(d)
}

/// A hay rake: a head bar with twelve wooden teeth, two bows bracing it to the shaft, and a
/// hole through the shaft's end.
fn rake(merged: bool, wood: &'static str) -> Drawn {
    let mut d = Drawn::new();
    let (half, bar_y) = (0.175, 0.07);
    let bar = rounded(
        [-half, bar_y, -0.016],
        [half, bar_y + 0.034, 0.016],
        0.005,
        if merged { 1 } else { 2 },
    );
    d.piece(
        "bar",
        bar,
        wood,
        [-half, bar_y, -0.016],
        [half, bar_y + 0.034, 0.016],
    );
    let mut teeth = Vec::new();
    for k in 0..12 {
        let x = -half + 0.015 + (2.0 * half - 0.03) * f64::from(k) / 11.0;
        // A tooth bends forward to its point; merged it runs straight there, its bend inside
        // the same bounds.
        let mut stations = vec![
            ([x, bar_y + 0.01, 0.0], [0.0055, 0.0055]),
            ([x, 0.004, 0.0035], [0.004, 0.004]),
            ([x, 0.0, 0.0055], [0.002, 0.002]),
        ];
        Member::new(stations.clone(), [0.0, 0.0, 1.0]).extent_into(&mut d.extent);
        if merged {
            stations.remove(1);
        }
        let tooth = Member::new(stations, [0.0, 0.0, 1.0]);
        teeth.push(tooth.geometry(if merged { 4 } else { 6 }));
    }
    d.pieces.push(("teeth".into(), join(teeth), wood));
    let mut bows = Vec::new();
    for side in [-1.0, 1.0] {
        let bow = Member::new(
            vec![
                ([side * 0.12, bar_y + 0.03, 0.0], [0.006, 0.006]),
                ([side * 0.07, bar_y + 0.12, 0.0], [0.006, 0.006]),
                ([side * 0.012, bar_y + 0.24, 0.0], [0.006, 0.006]),
            ],
            [0.0, 0.0, 1.0],
        );
        bow.extent_into(&mut d.extent);
        bows.push(bow.geometry(if merged { 4 } else { 6 }));
    }
    d.pieces.push(("bows".into(), join(bows), wood));
    let (handle, hook, hole) = haft(bar_y + 0.02, bar_y + 1.4, [0.015, 0.015], 0.004, merged);
    handle.extent_into(&mut d.extent);
    d.pieces.push((
        "shaft".into(),
        handle.geometry(if merged { 8 } else { 10 }).subtract(hole),
        wood,
    ));
    d.hook = Some(hook);
    d.boxes = vec![
        ([-0.012, bar_y, -0.012], [0.012, bar_y + 1.4, 0.012]),
        ([-half, 0.0, -0.016], [half, bar_y + 0.034, 0.016]),
    ];
    d
}

// ---------------------------------------------------------------------------------------------
// The hand tool.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:hand-tool`: an axe, a hatchet, a bow saw, a sickle, a claw hammer, a spade, a
    /// garden fork or a hay rake, its iron forged and its handle worn.
    HandTool,
    ThingClass::small()
);

/// The tools a hand tool may be.
const TOOLS: &[&str] = &[
    "axe", "hatchet", "saw", "sickle", "hammer", "spade", "fork", "rake",
];

const TOOL_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "tool",
        range: ParamRange::Choice(TOOLS),
        doc: "which tool",
    },
    ParamSpec {
        name: "handle",
        range: ParamRange::Choice(&["weathered", "oiled"]),
        doc: "a silvered handle left out, or an oiled one",
    },
    DETAIL,
];

const TOOL_STATES: &[StateSpec] = states!("rest", ["flat", "lean", "hung"], "hung");

/// The turn of a tool lying flat: its length along X, its flat side down, its head's width
/// along Z.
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

impl HandTool {
    /// The tool drawn upright.
    fn drawn(request: &ThingRequest, params: &Params) -> Result<Drawn, ValidationError> {
        let merged = is_merged(request);
        let wood = if params.choice("handle") == "oiled" {
            "furniture"
        } else {
            "weathered"
        };
        match params.choice("tool") {
            "axe" => {
                let length = 0.75 + 0.15 * request.stream("haft").unit();
                Ok(axe(1.0, length, merged, wood))
            }
            "hatchet" => Ok(axe(
                0.75,
                0.38 + 0.04 * request.stream("haft").unit(),
                merged,
                wood,
            )),
            "saw" => saw(merged, wood),
            "sickle" => Ok(sickle(merged, wood)),
            "hammer" => Ok(hammer(merged, wood)),
            "spade" => spade(merged, wood),
            "fork" => fork(merged, wood),
            _ => Ok(rake(merged, wood)),
        }
    }

    /// How the tool rests: upright, or laid flat.
    fn turn(request: &ThingRequest) -> DQuat {
        if request.state_of(TOOL_STATES, REST) == "flat" {
            flat()
        } else {
            DQuat::IDENTITY
        }
    }
}

impl Family for HandTool {
    family_basics!("village:hand-tool", "tool", TOOL_PARAMS, TOOL_STATES, 3);

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, TOOL_PARAMS, self.id());
        Self::drawn(request, &params).map_or([0.3, 0.3, 0.05], |d| {
            turned(&d.extent, Self::turn(request)).size()
        })
    }

    fn hook(&self, request: &ThingRequest) -> Option<[f64; 3]> {
        let params = Params::lenient(request, TOOL_PARAMS, self.id());
        let d = Self::drawn(request, &params).ok()?;
        let turn = Self::turn(request);
        let e = turned(&d.extent, turn);
        let hook = turn * DVec3::from_array(d.hook?) + e.shift();
        Some(hook.to_array())
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, TOOL_PARAMS, self.id())?;
        request.check_states(TOOL_STATES, self.id())?;
        let class = &self.class;
        let d = Self::drawn(request, &params)?;
        let turn = Self::turn(request);
        let on = Pose::default().rotated(turn);
        let mut part = Part::builder("village:hand-tool");
        for (id, geometry, slot) in d.pieces {
            let uv = if slot == "cast_iron" {
                UvMode::Box
            } else {
                UvMode::Intrinsic
            };
            part = part.element(fine(
                Element::new(id, moved(geometry, on), slot).uv(uv),
                class,
            ));
        }
        let wood = if params.choice("handle") == "oiled" {
            "furniture"
        } else {
            "weathered"
        };
        let light: Vec<Geometry> = d
            .boxes
            .iter()
            .map(|(lo, hi)| moved(cube(*lo, *hi), on))
            .collect();
        part = part.element(middle(
            Element::new("tool-light", join(light), wood).uv(UvMode::Box),
            class,
        ));
        if let Some((lo, hi)) = d.boxes.first() {
            part = part.element(coarse(
                Element::new("tool-far", moved(cube(*lo, *hi), on), wood),
                class,
            ));
        }
        let extent = turned(&d.extent, turn);
        let tags: &[&str] = &["tool"];
        finish(self, part, &extent, tags, &[], request)
    }
}

/// The axe stuck in a chopping block: its pieces in a frame whose origin is where its bit has
/// gone 2 cm into the wood's top, the haft rising 25 degrees off the level toward +X.
pub(crate) fn stuck_axe(merged: bool) -> Vec<(String, Geometry, &'static str)> {
    let d = axe(1.0, 0.8, merged, "weathered");
    let pose = stuck_pose();
    d.pieces
        .into_iter()
        .map(|(id, geometry, slot)| (id, moved(geometry, pose), slot))
        .collect()
}

/// The stuck axe's pose: its bit's middle 2 cm under the origin.
fn stuck_pose() -> Pose {
    let a = 25_f64.to_radians();
    let (s, c) = a.sin_cos();
    let turn = DQuat::from_mat3(&DMat3::from_cols(
        DVec3::new(s, -c, 0.0),
        DVec3::new(c, s, 0.0),
        DVec3::Z,
    ));
    let bit = DVec3::new(0.14, 0.064, 0.0);
    Pose::at((DVec3::new(0.0, -0.02, 0.0) - turn * bit).to_array()).rotated(turn)
}

/// The stuck axe's bounds, conservatively, once placed by `pose`.
pub(crate) fn stuck_axe_bounds(pose: Pose) -> (DVec3, DVec3) {
    let d = axe(1.0, 0.8, false, "weathered");
    let whole = pose.compose(stuck_pose());
    let mut e = Extent::new();
    for x in [d.extent.lo.x, d.extent.hi.x] {
        for y in [d.extent.lo.y, d.extent.hi.y] {
            for z in [d.extent.lo.z, d.extent.hi.z] {
                e.add(whole.transform_point(DVec3::new(x, y, z)).to_array());
            }
        }
    }
    (e.lo, e.hi)
}

// ---------------------------------------------------------------------------------------------
// The broom.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:broom`: a besom of straw bound twice to a bent handle.
    Broom,
    ThingClass::small()
);

const BROOM_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([1.2, 1.4]),
        doc: "the handle, metres",
    },
    DETAIL,
];

const BROOM_STATES: &[StateSpec] = states!("rest", ["lean", "flat"], "lean");

impl Broom {
    fn drawn(request: &ThingRequest, params: &Params) -> Drawn {
        let merged = is_merged(request);
        let mut d = Drawn::new();
        let mut rng = request.stream("broom");
        let head = 0.4;
        let length = params.float("length");
        // The head: from the binding's round down to the splayed tips, each station the same
        // count of points so the loft runs straight.
        let n = 16;
        let section = |rx: f64, rz: f64, jitter: f64, rng: &mut SplitMix64| {
            (0..n)
                .map(|k| {
                    let a = TAU * f64::from(k) / f64::from(n);
                    let r = 1.0 + rng.range(-jitter, jitter);
                    [rx * r * a.cos(), rz * r * a.sin()]
                })
                .collect::<Vec<_>>()
        };
        let stations = [
            (head, 0.035, 0.035, 0.0),
            (head * 0.8, 0.055, 0.04, 0.02),
            (head * 0.35, 0.095, 0.045, 0.04),
            (0.0, 0.12, 0.05, 0.08),
        ];
        let mut lofts = Vec::new();
        for (y, rx, rz, jitter) in stations {
            let points = section(rx, rz, jitter, &mut rng);
            for [x, z] in &points {
                d.extent.add([*x, y, -*z]);
            }
            lofts.push(LoftStation::at_y(y, Profile2D::polygon(points)));
        }
        lofts.reverse();
        d.pieces
            .push(("head".into(), Geometry::loft(lofts), "straw"));
        // Two bindings round the head.
        for (k, y) in [head * 0.9, head * 0.72].into_iter().enumerate() {
            let t = (head - y) / (head - head * 0.8);
            let (rx, rz) = (
                0.035 + (0.055 - 0.035) * t + 0.002,
                0.035 + (0.04 - 0.035) * t + 0.002,
            );
            let around = if merged { 6 } else { 12 };
            let ring: Vec<[f64; 3]> = (0..around)
                .map(|j| {
                    let a = TAU * f64::from(j) / f64::from(around);
                    [rx * a.cos(), y, rz * a.sin()]
                })
                .collect();
            let band = Geometry::sweep_curve_closed(
                Profile2D::circle(0.0035, if merged { 4 } else { 5 }),
                Spine3D::polyline(ring),
            );
            d.extent.add_box(
                [-rx - 0.004, y - 0.004, -rz - 0.004],
                [rx + 0.004, y + 0.004, rz + 0.004],
            );
            d.pieces.push((format!("binding-{k}"), band, "twine"));
        }
        let bend = rng.range(-0.012, 0.012);
        let handle = Member::new(
            (0..=4)
                .map(|k| {
                    let t = f64::from(k) / 4.0;
                    (
                        [bend * (PI * t).sin(), head * 0.75 + (length) * t, 0.0],
                        [0.016, 0.016],
                    )
                })
                .collect(),
            [0.0, 0.0, 1.0],
        );
        d.member(
            "handle",
            &handle,
            if merged { 6 } else { 12 },
            "furniture_inner",
        );
        d.boxes = vec![
            ([-0.014, head, -0.014], [0.014, head * 0.75 + length, 0.014]),
            ([-0.1, 0.0, -0.04], [0.1, head, 0.04]),
        ];
        d
    }

    fn turn(request: &ThingRequest) -> DQuat {
        if request.state_of(BROOM_STATES, REST) == "flat" {
            flat()
        } else {
            DQuat::IDENTITY
        }
    }
}

impl Family for Broom {
    family_basics!("village:broom", "broom", BROOM_PARAMS, BROOM_STATES, 4);

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, BROOM_PARAMS, self.id());
        turned(&Self::drawn(request, &params).extent, Self::turn(request)).size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, BROOM_PARAMS, self.id())?;
        request.check_states(BROOM_STATES, self.id())?;
        let class = &self.class;
        let d = Self::drawn(request, &params);
        let turn = Self::turn(request);
        let on = Pose::default().rotated(turn);
        let mut part = Part::builder("village:broom");
        for (id, geometry, slot) in d.pieces {
            let uv = if slot == "straw" {
                UvMode::Box
            } else {
                UvMode::Intrinsic
            };
            part = part.element(fine(
                Element::new(id, moved(geometry, on), slot).uv(uv),
                class,
            ));
        }
        let light: Vec<Geometry> = d
            .boxes
            .iter()
            .map(|(lo, hi)| moved(cube(*lo, *hi), on))
            .collect();
        part = part
            .element(middle(
                Element::new("broom-light", join(light), "straw").uv(UvMode::Box),
                class,
            ))
            .element(coarse(
                Element::new(
                    "broom-far",
                    moved(cube(d.boxes[0].0, d.boxes[0].1), on),
                    "furniture_inner",
                ),
                class,
            ));
        finish(
            self,
            part,
            &turned(&d.extent, turn),
            &["tool", "broom"],
            &[],
            request,
        )
    }
}

// ---------------------------------------------------------------------------------------------
// The tool rack.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:tool-rack`: a batten on the wall with iron pegs, and a second under it to keep
    /// what hangs off the wall, the hook sockets `peg-0` along it.
    ToolRack,
    ThingClass::furniture()
);

const RACK_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([1.0, 1.6]),
        doc: "metres",
    },
    ParamSpec {
        name: "pegs",
        range: ParamRange::Int([4, 6]),
        doc: "how many pegs",
    },
    DETAIL,
];

const RACK_STATES: &[StateSpec] = states!("battens", ["two", "one"], "two");

/// The rack's height and depth: battens and pegs.
const RACK: [f64; 2] = [0.2, 0.1];

impl Family for ToolRack {
    family_basics!(
        "village:tool-rack",
        "tool-rack",
        RACK_PARAMS,
        RACK_STATES,
        3
    );

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, RACK_PARAMS, self.id());
        [params.float("length"), RACK[0], RACK[1]]
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, RACK_PARAMS, self.id())?;
        request.check_states(RACK_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let l = params.float("length");
        let pegs = u32::try_from(params.int("pegs")).unwrap_or(4);
        let two = request.state_of(RACK_STATES, "battens") == "two";
        let mut rng = SplitMix64::new(request.seed ^ fnv1a("rack"));
        let bevel = if merged { 1 } else { 2 };
        let top_y = RACK[0] - 0.075;
        let mut battens = vec![rounded(
            [-l * 0.5, top_y, 0.0],
            [l * 0.5, RACK[0], 0.026],
            0.005,
            bevel,
        )];
        if two {
            battens.push(rounded(
                [-l * 0.5 + 0.04, 0.0, 0.0],
                [l * 0.5 - 0.04, 0.06, 0.022],
                0.005,
                bevel,
            ));
        }
        let mut part = Part::builder("village:tool-rack").element(fine(
            Element::new("battens", join(battens), "weathered").uv(UvMode::Box),
            class,
        ));
        // The pegs: iron rods out of the batten, tipped up, with a knob; nails at the ends.
        let peg_y = top_y + 0.035;
        let mut iron = Vec::new();
        for k in 0..pegs {
            let x = -l * 0.5 + l * (f64::from(k) + 0.5) / f64::from(pegs) + rng.range(-0.01, 0.01);
            let rise = 0.012;
            let peg = Member::new(
                vec![
                    ([x, peg_y, 0.01], [0.006, 0.006]),
                    ([x, peg_y + rise, RACK[1] - 0.012], [0.0055, 0.0055]),
                ],
                [0.0, 1.0, 0.0],
            );
            iron.push(peg.geometry(if merged { 6 } else { 8 }));
            iron.push(
                Geometry::ball(0.009, if merged { 3 } else { 4 }).placed(Pose::at([
                    x,
                    peg_y + rise,
                    RACK[1] - 0.009,
                ])),
            );
            part = part.socket(Socket::new(
                format!("peg-{k}"),
                Pose::at([x, peg_y + rise * 0.7, RACK[1] - 0.03]),
            ));
        }
        if !merged {
            for x in [-l * 0.5 + 0.03, l * 0.5 - 0.03] {
                iron.push(super::shapes::nail(
                    [x, top_y + 0.0375, 0.026],
                    [0.0, 0.0, 1.0],
                    0.005,
                ));
                if two {
                    iron.push(super::shapes::nail(
                        [x + x.signum() * -0.03, 0.03, 0.022],
                        [0.0, 0.0, 1.0],
                        0.005,
                    ));
                }
            }
        }
        part = part
            .element(fine(
                Element::new("pegs", join(iron), "iron").uv(UvMode::Box),
                class,
            ))
            .element(middle(
                Element::new(
                    "rack-light",
                    cube([-l * 0.5, top_y, 0.0], [l * 0.5, RACK[0], 0.026]),
                    "weathered",
                )
                .uv(UvMode::Box),
                class,
            ))
            .element(coarse(
                Element::new(
                    "rack-far",
                    cube([-l * 0.5, top_y, 0.0], [l * 0.5, RACK[0], 0.026]),
                    "weathered",
                ),
                class,
            ));
        let mut extent = Extent::new();
        extent.add_box([-l * 0.5, 0.0, 0.0], [l * 0.5, RACK[0], RACK[1]]);
        finish(self, part, &extent, &["tool-rack"], &[], request)
    }
}
