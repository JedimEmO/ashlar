//! The street: signposts, shop signs, stalls, washing lines, lamp posts and notice boards.
//!
//! Each family here is registered by [`super::families`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].
//!
//! Boards and symbols are flat outlines extruded square to a face (`slab`), so their bounds
//! are their outlines' and a family's footprint is worked out from them. The washing and the
//! awning are hung by [`ashlar_cloth::hang()`] once a layout and kept for the process.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    clippy::too_many_lines,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a family's names are literals; a family is drawn in one place"
)]

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use ashlar::glam::{DMat3, DQuat, DVec3};
use ashlar::{
    Axis, CapBevel, Collision, Element, Geometry, GridBack, Joint, Part, Pose, Profile2D, Socket,
    SocketSurface, Spine3D, UvMode, ValidationError,
};
use ashlar_cloth::{Collider, Draped, HangSpec, Hold, Weight, hang};
use ashlar_things::{
    Family, ParamRange, ParamSpec, SplitMix64, StateSpec, Thing, ThingClass, ThingRequest,
};

use super::outdoors::{
    DETAIL, Extent, family_basics, family_struct, finish, intrinsic_rope, is_merged, join, moved,
    pole, rot_x, rot_y, seg, states,
};
use super::shapes;
use super::{Params, coarse, cube, fine, middle, rounded, tiers};

/// Every family of this file.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![
        Arc::new(Signpost::new()),
        Arc::new(ShopSign::new()),
        Arc::new(MarketStall::new()),
        Arc::new(WashingLine::new()),
        Arc::new(LampPost::new()),
        Arc::new(NoticeBoard::new()),
    ]
}

/// Each slot this file's families wear, and the showcase material it is bound to.
pub const SLOTS: &[(&str, &str)] = &[
    ("awning", "showcase:awning"),
    ("washing", "showcase:linen"),
    ("light", "showcase:lamp-glow"),
    ("parchment", "showcase:parchment"),
];

/// A flat `outline` (`[across, up]` points) extruded `depth` along `normal` from the plane
/// through `origin` spanned by `right` and `up`: a board, a symbol, an arrow.
pub(crate) fn slab(
    outline: &[[f64; 2]],
    origin: DVec3,
    right: DVec3,
    up: DVec3,
    normal: DVec3,
    depth: f64,
) -> Geometry {
    // An extrusion's profile is `[x, z]`, extruded along +Y: lay X on `right`, Y on `normal`
    // and Z on `up`, or on `-up` (the profile mirrored) when that frame is left-handed.
    let flip = right.dot(normal.cross(up)) < 0.0;
    let z = if flip { -up } else { up };
    let turn = DQuat::from_mat3(&DMat3::from_cols(right, normal, z));
    let profile: Vec<[f64; 2]> = outline
        .iter()
        .map(|[a, b]| [*a, if flip { -*b } else { *b }])
        .collect();
    Geometry::extrude(profile, depth).placed(Pose::at(origin.to_array()).rotated(turn))
}

/// The points of a slab, for its extents.
fn slab_points(
    outline: &[[f64; 2]],
    origin: DVec3,
    right: DVec3,
    up: DVec3,
    normal: DVec3,
    depth: f64,
) -> Vec<DVec3> {
    outline
        .iter()
        .flat_map(|[a, b]| {
            let p = origin + right * *a + up * *b;
            [p, p + normal * depth]
        })
        .collect()
}

/// A symbol's outline, `size` across, centred on the origin.
fn symbol(name: &str, size: f64) -> Vec<[f64; 2]> {
    shapes::symbol(name)
        .unwrap_or_else(|| vec![[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8]])
        .into_iter()
        .map(|[x, y]| [(x - 0.5) * size, (y - 0.5) * size])
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The signpost.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:signpost`: a square post with a pyramid cap and one to three pointed finger
    /// boards through it, each with a raised symbol.
    Signpost,
    ThingClass::furniture()
);

/// What a signpost's boards carry.
const SIGN_SYMBOLS: &[&str] = &["wheat", "key", "wave", "loaf"];

const SIGNPOST_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "arms",
        range: ParamRange::Int([1, 3]),
        doc: "finger boards",
    },
    ParamSpec {
        name: "heading-0",
        range: ParamRange::Float([-PI, PI]),
        doc: "the first board's heading, radians about +Y from +X",
    },
    ParamSpec {
        name: "heading-1",
        range: ParamRange::Float([-PI, PI]),
        doc: "the second board's heading",
    },
    ParamSpec {
        name: "heading-2",
        range: ParamRange::Float([-PI, PI]),
        doc: "the third board's heading",
    },
    ParamSpec {
        name: "symbol-0",
        range: ParamRange::Choice(SIGN_SYMBOLS),
        doc: "the first board's symbol",
    },
    ParamSpec {
        name: "symbol-1",
        range: ParamRange::Choice(SIGN_SYMBOLS),
        doc: "the second board's symbol",
    },
    ParamSpec {
        name: "symbol-2",
        range: ParamRange::Choice(SIGN_SYMBOLS),
        doc: "the third board's symbol",
    },
    DETAIL,
];

const SIGNPOST_STATES: &[StateSpec] = states!("lean", ["upright", "leaning"], "upright");

/// A finger board's outline: a tail through the post, then the board to its point.
const ARROW: [[f64; 2]; 5] = [
    [-0.07, -0.06],
    [0.4, -0.06],
    [0.48, 0.0],
    [0.4, 0.06],
    [-0.07, 0.06],
];
/// The boards' heights.
const ARM_Y: [f64; 3] = [2.14, 1.97, 1.8];
/// The post's height and cap.
const SIGN_POST: [f64; 2] = [2.3, 2.4];

/// One finger board: its heading, its height and its symbol.
struct Arm {
    heading: f64,
    y: f64,
    symbol: String,
}

impl Signpost {
    fn arms(params: &Params) -> Vec<Arm> {
        let n = usize::try_from(params.int("arms")).unwrap_or(1).clamp(1, 3);
        (0..n)
            .map(|k| Arm {
                heading: params.float(&format!("heading-{k}")),
                y: ARM_Y[k],
                symbol: params.choice(&format!("symbol-{k}")).to_owned(),
            })
            .collect()
    }

    /// The lean of the whole post, about Z at its foot.
    fn lean(request: &ThingRequest) -> DQuat {
        if request.state_of(SIGNPOST_STATES, "lean") == "leaning" {
            DQuat::from_rotation_z(0.05)
        } else {
            DQuat::IDENTITY
        }
    }

    fn extent(request: &ThingRequest, params: &Params) -> Extent {
        let lean = Self::lean(request);
        let mut e = Extent::new();
        let mut take = |p: DVec3| e.add((lean * p).to_array());
        for x in [-1.0, 1.0] {
            for z in [-1.0, 1.0] {
                take(DVec3::new(0.05 * x, 0.0, 0.05 * z));
                for y in [SIGN_POST[0] - 0.01, SIGN_POST[0] + 0.015] {
                    take(DVec3::new(0.065 * x, y, 0.065 * z));
                }
            }
        }
        take(DVec3::new(0.0, SIGN_POST[1], 0.0));
        for arm in Self::arms(params) {
            let (dir, up, normal) = arm_frame(arm.heading);
            let origin = DVec3::new(0.0, arm.y, 0.0) - normal * 0.0125;
            for p in slab_points(&ARROW, origin, dir, up, normal, 0.025) {
                take(p);
            }
        }
        e
    }
}

/// A board's frame at `heading`: along it, up, and out of its face.
fn arm_frame(heading: f64) -> (DVec3, DVec3, DVec3) {
    let turn = rot_y(heading);
    (turn * DVec3::X, DVec3::Y, turn * DVec3::Z)
}

impl Family for Signpost {
    family_basics!(
        "village:signpost",
        "signpost",
        SIGNPOST_PARAMS,
        SIGNPOST_STATES,
        3
    );

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, SIGNPOST_PARAMS, self.id());
        Self::extent(request, &params).size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, SIGNPOST_PARAMS, self.id())?;
        request.check_states(SIGNPOST_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let lean = Pose::default().rotated(Self::lean(request));
        let bevel = if merged { 1 } else { 2 };
        let post = rounded(
            [-0.05, 0.0, -0.05],
            [0.05, SIGN_POST[0], 0.05],
            0.008,
            bevel,
        );
        let cap = Geometry::hull([
            [-0.065, SIGN_POST[0] - 0.01, -0.065],
            [0.065, SIGN_POST[0] - 0.01, -0.065],
            [0.065, SIGN_POST[0] - 0.01, 0.065],
            [-0.065, SIGN_POST[0] - 0.01, 0.065],
            [-0.065, SIGN_POST[0] + 0.015, -0.065],
            [0.065, SIGN_POST[0] + 0.015, -0.065],
            [0.065, SIGN_POST[0] + 0.015, 0.065],
            [-0.065, SIGN_POST[0] + 0.015, 0.065],
            [0.0, SIGN_POST[1], 0.0],
        ]);
        let mut part = Part::builder("village:signpost")
            .element(fine(
                super::outdoors::upright(Element::new("post", moved(post, lean), "weathered"))
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
                class,
            ))
            .element(fine(
                Element::new("cap", moved(cap, lean), "weathered").uv(UvMode::Box),
                class,
            ));
        let mut boards = Vec::new();
        let mut symbols = Vec::new();
        let mut light = vec![cube([-0.05, 0.0, -0.05], [0.05, SIGN_POST[1], 0.05])];
        for arm in Self::arms(&params) {
            let (dir, up, normal) = arm_frame(arm.heading);
            let origin = DVec3::new(0.0, arm.y, 0.0) - normal * 0.0125;
            boards.push(
                slab(&ARROW, origin, dir, up, normal, 0.025)
                    .with_cap_bevel(CapBevel::fillet(0.004, if merged { 1 } else { 2 })),
            );
            light.push(Geometry::hull(
                slab_points(&ARROW[..4], origin, dir, up, normal, 0.025)
                    .into_iter()
                    .map(|p| p.to_array()),
            ));
            let outline = symbol(&arm.symbol, 0.08);
            let at = DVec3::new(0.0, arm.y, 0.0) + dir * 0.24;
            // Merged, a board shows its symbol on its face alone.
            for side in if merged { &[1.0][..] } else { &[1.0, -1.0][..] } {
                symbols.push(slab(
                    &outline,
                    at + normal * (side * 0.012),
                    dir,
                    up,
                    normal * *side,
                    0.0035,
                ));
            }
        }
        part = part
            .element(fine(
                Element::new("boards", moved(join(boards), lean), "painted").uv(UvMode::Box),
                class,
            ))
            .element(fine(
                Element::new("symbols", moved(join(symbols), lean), "iron").uv(UvMode::Box),
                class,
            ))
            .element(middle(
                Element::new("sign-light", moved(join(light), lean), "painted").uv(UvMode::Box),
                class,
            ))
            .element(coarse(
                Element::new(
                    "sign-far",
                    moved(cube([-0.05, 0.0, -0.05], [0.05, SIGN_POST[1], 0.05]), lean),
                    "weathered",
                ),
                class,
            ));
        finish(
            self,
            part,
            &Self::extent(request, &params),
            &["signpost"],
            &[],
            request,
        )
    }
}

// ---------------------------------------------------------------------------------------------
// The shop sign.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:shop-sign`: a framed board hung from two rings under a wrought bracket with a
    /// curl, its trade's symbol raised in copper on both faces, swinging in the wind.
    ShopSign,
    ThingClass::furniture()
);

/// The trades a shop sign shows.
const TRADES: &[&str] = &["loaf", "shuttle", "quill", "tankard", "key"];

const SHOP_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "symbol",
        range: ParamRange::Choice(TRADES),
        doc: "the trade",
    },
    ParamSpec {
        name: "size",
        range: ParamRange::Float([0.0, 1.0]),
        doc: "a board of 0.5 by 0.36 to 0.6 by 0.44 m",
    },
    DETAIL,
];

const NO_STATES: &[StateSpec] = &[];

/// The shop sign's layout: the board's half-length along Z and height, and the bracket's
/// height.
fn shop_layout(params: &Params) -> (f64, f64, f64) {
    let k = 0.9 + 0.2 * params.float("size");
    let (half, tall) = (0.275 * k, 0.4 * k);
    (half, tall, tall + 0.045)
}

/// Where the board's middle is out from the wall.
const SIGN_Z: f64 = 0.4;

impl Family for ShopSign {
    family_basics!("village:shop-sign", "shop-sign", SHOP_PARAMS, NO_STATES, 3);

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, SHOP_PARAMS, self.id());
        Self::extent(&params).size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, SHOP_PARAMS, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let (half, tall, by) = shop_layout(&params);
        let r = 0.008;
        let wire = if merged { 6 } else { 8 };
        // The bracket: a plate on the wall, a bar out from it, a brace rising into the bar and
        // a curl at its end.
        let plate = rounded([-0.05, by - 0.3, 0.0], [0.05, by + 0.06, 0.012], 0.003, 1);
        let bar = pole([0.0, by, 0.01], [0.0, by, 0.64], r, r, wire);
        let brace = Geometry::sweep_curve(
            Profile2D::circle(r, wire),
            Spine3D::filleted(
                [
                    [0.0, by - 0.26, 0.012],
                    [0.0, by - 0.02, 0.3],
                    [0.0, by, 0.36],
                    [0.0, by, 0.5],
                ],
                0.03,
                if merged { 2 } else { 4 },
            )?,
        );
        let curl = Geometry::sweep_curve(
            Profile2D::circle(r, wire),
            Spine3D::arc_3pt(
                [0.0, by, 0.64],
                [0.0, by - 0.035, 0.675],
                [0.0, by - 0.07, 0.64],
                if merged { 6 } else { 10 },
            ),
        );
        let mut iron = vec![plate, bar, brace, curl];
        if !merged {
            for y in [by - 0.26, by + 0.03] {
                iron.push(shapes::nail([0.0, y, 0.012], [0.0, 0.0, 1.0], 0.007));
            }
        }
        // The board hangs from two rings: the rings, the eyes in the board's top, the board,
        // its frame and its symbol all swing with the sign.
        let top = by - 0.045;
        let mut rings = Vec::new();
        for z in [SIGN_Z - half + 0.06, SIGN_Z + half - 0.06] {
            let around = if merged { 6 } else { 10 };
            let loop_points: Vec<[f64; 3]> = (0..around)
                .map(|k| {
                    let a = TAU * f64::from(k) / f64::from(around);
                    [0.016 * a.cos(), by - 0.014 + 0.016 * a.sin(), z]
                })
                .collect();
            rings.push(Geometry::sweep_curve_closed(
                Profile2D::circle(0.003, if merged { 4 } else { 5 }),
                Spine3D::polyline(loop_points),
            ));
            rings.push(pole(
                [0.0, top - 0.01, z],
                [0.0, by - 0.026, z],
                0.0035,
                0.0035,
                if merged { 4 } else { 6 },
            ));
        }
        let board = rounded(
            [-0.011, 0.0, SIGN_Z - half],
            [0.011, top, SIGN_Z + half],
            0.004,
            1,
        );
        let f = 0.025;
        let frame = join([
            rounded(
                [-0.016, top - f, SIGN_Z - half],
                [0.016, top, SIGN_Z + half],
                0.004,
                1,
            ),
            rounded(
                [-0.016, 0.0, SIGN_Z - half],
                [0.016, f, SIGN_Z + half],
                0.004,
                1,
            ),
            rounded(
                [-0.0155, 0.004, SIGN_Z - half + 0.0005],
                [0.0155, top - 0.004, SIGN_Z - half + f],
                0.004,
                1,
            ),
            rounded(
                [-0.0155, 0.004, SIGN_Z + half - f],
                [0.0155, top - 0.004, SIGN_Z + half - 0.0005],
                0.004,
                1,
            ),
        ]);
        let outline = symbol(
            params.choice("symbol"),
            (tall - 2.0 * f).min(2.0 * half - 2.0 * f) * 0.9,
        );
        let centre = DVec3::new(0.0, top * 0.5, SIGN_Z);
        let symbols = join([1.0, -1.0].map(|side: f64| {
            slab(
                &outline,
                centre + DVec3::X * (side * 0.0105),
                DVec3::Z * side,
                DVec3::Y,
                DVec3::X * side,
                0.008,
            )
        }));
        let (_, second) = tiers(class);
        let mut part = Part::builder("village:shop-sign")
            .joint(Joint::swing(
                "sign",
                Pose::at([0.0, by, SIGN_Z]).rotated(rot_y(-FRAC_PI_2)),
                0.12,
            ))
            .element(fine(
                Element::new("bracket", join(iron), "iron").uv(UvMode::Box),
                class,
            ))
            .element(fine(
                Element::new("rings", join(rings), "iron").on_joint("sign"),
                class,
            ))
            .element(
                Element::new("board", board, "painted")
                    .uv(UvMode::Box)
                    .on_joint("sign"),
            );
        // Merged, the frame is the board's own edge.
        if !merged {
            part = part.element(fine(
                Element::new("frame", frame, "painted")
                    .uv(UvMode::Box)
                    .on_joint("sign"),
                class,
            ));
        }
        part = part
            .element(
                Element::new("symbol", symbols, "copper")
                    .uv(UvMode::Box)
                    .on_joint("sign")
                    .lod_size(second),
            )
            .element(middle(
                Element::new(
                    "bracket-light",
                    join([
                        cube([-0.05, by - 0.3, 0.0], [0.05, by + 0.06, 0.012]),
                        cube([-0.008, by - 0.008, 0.0], [0.008, by + 0.008, 0.66]),
                    ]),
                    "iron",
                ),
                class,
            ))
            .element(coarse(
                Element::new(
                    "bracket-far",
                    cube([-0.05, by - 0.3, 0.0], [0.05, by + 0.06, 0.66]),
                    "iron",
                ),
                class,
            ));
        finish(
            self,
            part,
            &Self::extent(&params),
            &["shop-sign", "sign"],
            &[],
            request,
        )
    }
}

impl ShopSign {
    fn extent(params: &Params) -> Extent {
        let (half, _, by) = shop_layout(params);
        let mut e = Extent::new();
        e.add_box([-0.05, 0.0, 0.0], [0.05, by + 0.06, SIGN_Z + half]);
        e.add([0.0, 0.0, 0.675 + 0.008]);
        e
    }
}

// ---------------------------------------------------------------------------------------------
// The market stall.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:market-stall`: a trestle counter between four posts, taller at the front, with
    /// a striped awning hung over the rails.
    MarketStall,
    ThingClass::furniture()
);

const STALL_PARAMS: &[ParamSpec] = &[DETAIL];

const STALL_STATES: &[StateSpec] = states!("awning", ["up", "furled"], "up");

/// The stall's half-width, and its posts' Z at the back and the front.
const STALL: [f64; 3] = [1.2, 0.1, 1.4];
/// The front and back posts' heights, and the counter's top.
const STALL_Y: [f64; 3] = [2.2, 1.9, 0.9];

/// The stall's awning, hung once a variant and detail.
fn awning(variant: u64, merged: bool) -> Result<Draped, ValidationError> {
    let _ = merged;
    shapes::memo(&format!("stall-awning-{variant}"), || {
        let x = STALL[0] - 0.02;
        hang(&HangSpec {
            size: [2.0 * x, 1.42],
            spacing: 0.06,
            thickness: 0.003,
            weight: Weight::Canvas,
            hold: Hold::Frame {
                near: [
                    [-x, STALL_Y[0] - 0.015, STALL[2]],
                    [x, STALL_Y[0] - 0.015, STALL[2]],
                ],
                far: [
                    [-x, STALL_Y[1] - 0.015, STALL[1]],
                    [x, STALL_Y[1] - 0.015, STALL[1]],
                ],
            },
            behind: None,
            colliders: Vec::new(),
            rumple: Some(ashlar_cloth::Rumple {
                amplitude: 0.01,
                wavelength: 0.4,
            }),
            seed: variant,
        })
    })
}

impl Family for MarketStall {
    family_basics!(
        "village:market-stall",
        "stall",
        STALL_PARAMS,
        STALL_STATES,
        2
    );

    fn footprint(&self, _request: &ThingRequest) -> [f64; 3] {
        Self::extent().size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let _ = Params::of(request, STALL_PARAMS, self.id())?;
        request.check_states(STALL_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let [hw, zb, zf] = STALL;
        let [front, back, counter] = STALL_Y;
        let bevel = if merged { 1 } else { 2 };
        let px = hw - 0.05;
        let mut frame = Vec::new();
        let mut posts = Vec::new();
        for (z, h) in [(zb, back), (zf, front)] {
            for x in [-px, px] {
                posts.push(rounded(
                    [x - 0.04, 0.0, z - 0.04],
                    [x + 0.04, h, z + 0.04],
                    0.008,
                    bevel,
                ));
            }
        }
        // The rails: through the posts' heads, a little past them, and down each side.
        frame.push(rounded(
            [-hw, front - 0.08, zf - 0.03],
            [hw, front - 0.02, zf + 0.03],
            0.006,
            bevel,
        ));
        frame.push(rounded(
            [-hw, back - 0.08, zb - 0.03],
            [hw, back - 0.02, zb + 0.03],
            0.006,
            bevel,
        ));
        let rise = (front - back).atan2(zf - zb);
        let run = (zf - zb).hypot(front - back);
        for x in [-px, px] {
            frame.push(
                Geometry::rounded_box([0.05, 0.05, run], 0.006, bevel)
                    .placed(Pose::at([x - 0.025, back - 0.12, zb]).rotated(rot_x(-rise))),
            );
        }
        let finials: Vec<Geometry> = [-px, px]
            .into_iter()
            .map(|x| {
                Geometry::revolve(
                    vec![
                        [0.0, 0.0],
                        [0.03, 0.0],
                        [0.022, 0.03],
                        [0.034, 0.06],
                        [0.03, 0.085],
                        [0.012, 0.1],
                        [0.0, 0.1],
                    ],
                    seg(merged, 16),
                )
                .placed(Pose::at([x, front, zf]))
            })
            .collect();
        // The counter: three boards on two trestles, a stretcher between them.
        let (cx, cz0, cz1) = (hw - 0.1, zb + 0.05, zf - 0.05);
        let mut table = Vec::new();
        for k in 0..3 {
            let z0 = cz0 + (cz1 - cz0) * f64::from(k) / 3.0;
            let z1 = cz0 + (cz1 - cz0) * f64::from(k + 1) / 3.0 - 0.006;
            table.push(rounded(
                [-cx, counter - 0.035, z0],
                [cx, counter, z1],
                0.005,
                bevel,
            ));
        }
        let mut legs = Vec::new();
        for x in [-cx + 0.25, cx - 0.25] {
            table.push(rounded(
                [x - 0.04, counter - 0.1, cz0 + 0.04],
                [x + 0.04, counter - 0.033, cz1 - 0.04],
                0.006,
                bevel,
            ));
            for (z0, z1) in [(cz0 + 0.1, cz0 + 0.3), (cz1 - 0.1, cz1 - 0.3)] {
                legs.push(pole(
                    [x, 0.008, z0],
                    [x, counter - 0.09, z1],
                    0.032,
                    0.028,
                    if merged { 6 } else { 8 },
                ));
            }
        }
        table.push(rounded(
            [-cx + 0.25, 0.25, 0.71],
            [cx - 0.25, 0.31, 0.79],
            0.006,
            bevel,
        ));
        let mut part = Part::builder("village:market-stall")
            .element(fine(
                super::outdoors::upright(Element::new("posts", join(posts), "weathered"))
                    .collision(Collision::Bounds),
                class,
            ))
            .element(fine(
                Element::new("rails", join(frame), "weathered").uv(UvMode::Box),
                class,
            ))
            .element(fine(
                Element::new("finials", join(finials), "weathered")
                    .uv(UvMode::Cylindrical { axis: Axis::Y }),
                class,
            ))
            .element(fine(
                Element::new("counter", join(table), "weathered")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
                class,
            ))
            .element(fine(
                Element::new("trestles", join(legs), "weathered").uv(UvMode::Intrinsic),
                class,
            ));
        if request.state_of(STALL_STATES, "awning") == "up" {
            let cloth = awning(request.seed % 2, merged)?;
            let geometry = if merged {
                super::outdoors::coarse_cloth(&cloth, 2)
            } else {
                cloth.geometry()
            };
            part = part.element(fine(Element::new("awning", geometry, "awning"), class));
            part = part.element(middle(
                Element::new(
                    "awning-light",
                    Geometry::hull([
                        [-hw + 0.02, front - 0.02, zf],
                        [hw - 0.02, front - 0.02, zf],
                        [-hw + 0.02, back - 0.02, zb],
                        [hw - 0.02, back - 0.02, zb],
                        [-hw + 0.02, front - 0.05, zf],
                        [hw - 0.02, front - 0.05, zf],
                        [-hw + 0.02, back - 0.05, zb],
                        [hw - 0.02, back - 0.05, zb],
                    ]),
                    "awning",
                ),
                class,
            ));
        } else {
            // Furled: rolled tight along the back rail.
            let roll = Geometry::revolve(
                vec![
                    [0.0, -hw + 0.05],
                    [0.06, -hw + 0.05],
                    [0.06, hw - 0.05],
                    [0.0, hw - 0.05],
                ],
                seg(merged, 16),
            )
            .placed(
                Pose::at([0.0, back + 0.04, zb + 0.02]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)),
            );
            part = part.element(fine(
                Element::new("furled", roll, "awning").uv(UvMode::Cylindrical { axis: Axis::X }),
                class,
            ));
        }
        part = part
            .element(middle(
                Element::new(
                    "stall-light",
                    join([
                        cube([-cx, counter - 0.1, cz0], [cx, counter, cz1]),
                        cube(
                            [-cx + 0.21, 0.0, cz0 + 0.1],
                            [-cx + 0.29, counter - 0.1, cz1 - 0.1],
                        ),
                        cube(
                            [cx - 0.29, 0.0, cz0 + 0.1],
                            [cx - 0.21, counter - 0.1, cz1 - 0.1],
                        ),
                        cube([-px - 0.04, 0.0, zb - 0.04], [-px + 0.04, back, zb + 0.04]),
                        cube([px - 0.04, 0.0, zb - 0.04], [px + 0.04, back, zb + 0.04]),
                        cube([-px - 0.04, 0.0, zf - 0.04], [-px + 0.04, front, zf + 0.04]),
                        cube([px - 0.04, 0.0, zf - 0.04], [px + 0.04, front, zf + 0.04]),
                    ]),
                    "weathered",
                ),
                class,
            ))
            .element(coarse(
                Element::new(
                    "stall-far",
                    join([
                        cube([-cx, 0.0, cz0], [cx, counter, cz1]),
                        Geometry::hull([
                            [-hw, front - 0.05, zf],
                            [hw, front - 0.05, zf],
                            [-hw, back - 0.05, zb],
                            [hw, back - 0.05, zb],
                            [-hw, front, zf],
                            [hw, front, zf],
                            [-hw, back, zb],
                            [hw, back, zb],
                        ]),
                    ]),
                    "awning",
                ),
                class,
            ))
            .socket(Socket::surface(
                "counter",
                Pose::at([0.0, counter, (cz0 + cz1) * 0.5]),
                SocketSurface::new([2.0 * cx - 0.1, cz1 - cz0 - 0.1]).clear(0.8),
            ));
        finish(
            self,
            part,
            &Self::extent(),
            &["stall", "container", "wood"],
            &["counter"],
            request,
        )
    }
}

impl MarketStall {
    fn extent() -> Extent {
        let mut e = Extent::new();
        e.add_box(
            [-STALL[0], 0.0, STALL[1] - 0.04],
            [STALL[0], STALL_Y[0] + 0.1, STALL[2] + 0.04],
        );
        e
    }
}

// ---------------------------------------------------------------------------------------------
// The washing line.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:washing-line`: a line between two forked posts with sheets, towels and cloths
    /// pegged on it, each swinging on its own stretch of line.
    WashingLine,
    ThingClass::furniture()
);

const LINE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "span",
        range: ParamRange::Float([3.0, 6.0]),
        doc: "post to post, metres",
    },
    ParamSpec {
        name: "pieces",
        range: ParamRange::Int([2, 5]),
        doc: "how many pieces hang on it, as far as they fit",
    },
    DETAIL,
];

const LINE_STATES: &[StateSpec] = states!("washing", ["out", "in"], "out");

/// How far either side of its line a piece of washing may fold.
const CALM: f64 = 0.06;

/// The line's height at its posts.
const LINE_Y: f64 = 1.8;
/// How far the posts' forks splay either side of the line.
const FORK: f64 = 0.12;

/// One piece of washing: its slot, its size and the line's stretch it hangs from.
struct Piece {
    slot: &'static str,
    size: [f64; 2],
    x: [f64; 2],
}

/// The line's points, `[x, y]`, from post to post.
fn line_points(span: f64) -> Result<Vec<[f64; 3]>, ValidationError> {
    Spine3D::catenary(
        [-span * 0.5, LINE_Y, 0.0],
        [span * 0.5, LINE_Y, 0.0],
        span * 0.06,
        32,
    )
    .evaluate("line")
}

/// The line's height at `x`.
pub(crate) fn line_height(points: &[[f64; 3]], x: f64) -> f64 {
    for pair in points.windows(2) {
        let ([x0, y0, _], [x1, y1, _]) = (pair[0], pair[1]);
        if (x0..=x1).contains(&x) {
            let t = if x1 > x0 { (x - x0) / (x1 - x0) } else { 0.0 };
            return y0 + (y1 - y0) * t;
        }
    }
    points.last().map_or(LINE_Y, |p| p[1])
}

impl WashingLine {
    fn pieces(request: &ThingRequest, params: &Params) -> Vec<Piece> {
        if request.state_of(LINE_STATES, "washing") == "in" {
            return Vec::new();
        }
        let span = params.float("span");
        let mut rng = request.stream("washing");
        let count = params.int("pieces");
        let mut out = Vec::new();
        let mut x = -span * 0.5 + 0.3;
        for _ in 0..count {
            let (slot, size) = match rng.next_u64() % 3 {
                0 => ("sheet", [1.4, 1.0]),
                1 => ("washing", [0.5, 0.8]),
                _ => ("washing", [0.4, 0.4]),
            };
            if x + size[0] > span * 0.5 - 0.3 {
                continue;
            }
            out.push(Piece {
                slot,
                size,
                x: [x, x + size[0]],
            });
            x += size[0] + rng.range(0.08, 0.2);
        }
        out
    }

    fn extent(params: &Params) -> Extent {
        let span = params.float("span");
        let mut e = Extent::new();
        e.add_box(
            [-span * 0.5 - 0.04, 0.0, -FORK - 0.016],
            [span * 0.5 + 0.04, LINE_Y + 0.14, FORK + 0.016],
        );
        e
    }
}

/// A piece of washing hung from its stretch of line, kept for the process.
fn hung_piece(
    piece: &Piece,
    points: &[[f64; 3]],
    span: f64,
    seed: u64,
) -> Result<Draped, ValidationError> {
    let [x0, x1] = piece.x;
    let (y0, y1) = (line_height(points, x0), line_height(points, x1));
    let w = x1 - x0;
    let sag = (span * 0.06 * (w / span).powi(2)).max(0.002);
    let key = format!(
        "washing-{x0:.6}-{x1:.6}-{y0:.6}-{y1:.6}-{:?}-{seed}",
        piece.size
    );
    shapes::memo(&key, || {
        // Pegged at its corners; a piece the solver stretches past its limit there is pegged
        // a little farther in, and then once more in the middle.
        let mut last = None;
        for pegs in [vec![0.1, 0.9], vec![0.15, 0.85], vec![0.1, 0.5, 0.9]] {
            match hang(&HangSpec {
                size: piece.size,
                spacing: if piece.size[0] > 1.0 { 0.07 } else { 0.05 },
                thickness: 0.002,
                weight: Weight::Linen,
                hold: Hold::Line {
                    from: [x0, y0 - 0.004, 0.0],
                    to: [x1, y1 - 0.004, 0.0],
                    sag,
                    pegs,
                },
                behind: None,
                // Still air: the piece hangs in the line's plane, and what its pegs gather
                // folds within a hand's breadth of it.
                colliders: [1.0, -1.0]
                    .into_iter()
                    .map(|side: f64| Collider::Plane {
                        point: [0.0, 0.0, -side * CALM],
                        normal: [0.0, 0.0, side],
                    })
                    .collect(),
                rumple: Some(ashlar_cloth::Rumple {
                    amplitude: 0.006,
                    wavelength: 0.3,
                }),
                seed,
            }) {
                Ok(draped) => return Ok(draped),
                Err(error) => last = Some(error),
            }
        }
        Err(last.expect("three tries"))
    })
}

impl Family for WashingLine {
    family_basics!(
        "village:washing-line",
        "washing",
        LINE_PARAMS,
        LINE_STATES,
        4
    );

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, LINE_PARAMS, self.id());
        Self::extent(&params).size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, LINE_PARAMS, self.id())?;
        request.check_states(LINE_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let span = params.float("span");
        let points = line_points(span)?;
        let mut rng = request.stream("posts");
        // The posts: poles with a fork at the top the line rests in.
        let mut posts = Vec::new();
        for side in [-1.0, 1.0] {
            let x = side * span * 0.5;
            posts.push(pole([x, 0.0, 0.0], [x, LINE_Y - 0.06, 0.0], 0.04, 0.034, 8));
            for z in [-FORK, FORK] {
                posts.push(pole(
                    [x, LINE_Y - 0.1, z * 0.1],
                    [x + rng.range(-0.01, 0.01), LINE_Y + 0.12, z],
                    0.022,
                    0.016,
                    6,
                ));
            }
        }
        let mut part = Part::builder("village:washing-line")
            .element(fine(
                Element::new("posts", join(posts), "weathered")
                    .uv(UvMode::Intrinsic)
                    .collision(Collision::Bounds),
                class,
            ))
            .element(fine(
                intrinsic_rope(
                    "line",
                    shapes::rope(
                        Spine3D::catenary(
                            [-span * 0.5, LINE_Y, 0.0],
                            [span * 0.5, LINE_Y, 0.0],
                            span * 0.06,
                            if merged { 16 } else { 32 },
                        ),
                        0.003,
                        6,
                    ),
                ),
                class,
            ));
        let mut pegs = Vec::new();
        let mut light = Vec::new();
        for (k, piece) in Self::pieces(request, &params).iter().enumerate() {
            let cloth = hung_piece(piece, &points, span, request.seed ^ k as u64)?;
            let [x0, x1] = piece.x;
            let (y0, y1) = (line_height(&points, x0), line_height(&points, x1));
            let chord = (y1 - y0).atan2(x1 - x0);
            let joint = format!("piece-{k}");
            part = part
                .joint(
                    Joint::swing(
                        joint.clone(),
                        Pose::at([(x0 + x1) * 0.5, (y0 + y1) * 0.5, 0.0])
                            .rotated(DQuat::from_rotation_z(chord)),
                        0.25,
                    )
                    .flexing(),
                )
                .element(fine(
                    Element::new(
                        format!("piece-{k}"),
                        if merged {
                            super::outdoors::coarse_cloth(&cloth, 2)
                        } else {
                            cloth.geometry()
                        },
                        piece.slot,
                    )
                    .on_joint(joint),
                    class,
                ));
            for share in [0.1, 0.9] {
                let x = x0 + (x1 - x0) * share;
                let y = line_height(&points, x);
                for z in [-0.0055, 0.0015] {
                    pegs.push(rounded(
                        [x - 0.006, y - 0.06, z],
                        [x + 0.006, y + 0.018, z + 0.004],
                        0.0015,
                        1,
                    ));
                }
            }
            let hang_y = (y0 + y1) * 0.5;
            light.push(cube(
                [x0, hang_y - piece.size[1], -0.004],
                [x1, hang_y - 0.01, 0.004],
            ));
        }
        if !pegs.is_empty() {
            part = part
                .element(fine(
                    Element::new("pegs", join(pegs), "weathered").uv(UvMode::Box),
                    class,
                ))
                .element(middle(
                    Element::new("washing-light", join(light), "washing"),
                    class,
                ));
        }
        let ends = [-1.0, 1.0].map(|side: f64| {
            let x = side * span * 0.5;
            cube([x - 0.035, 0.0, -0.035], [x + 0.035, LINE_Y + 0.08, 0.035])
        });
        part = part
            .element(middle(
                Element::new("posts-light", join(ends.clone()), "weathered"),
                class,
            ))
            .element(coarse(
                Element::new("posts-far", join(ends), "weathered"),
                class,
            ));
        finish(
            self,
            part,
            &Self::extent(&params),
            &["washing", "cloth"],
            &[],
            request,
        )
    }
}

// ---------------------------------------------------------------------------------------------
// The lamp post.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:lamp-post`: a post on a dressed footing block, an iron arm with a scroll, and a
    /// lantern hung from it whose panes glow as the green's lamp does.
    LampPost,
    ThingClass::furniture()
);

const LAMP_PARAMS: &[ParamSpec] = &[DETAIL];

const LAMP_STATES: &[StateSpec] = states!("lit", ["on", "off"], "on");

/// The post's top, the arm's height and reach, and the lantern's height.
const LAMP: [f64; 4] = [2.8, 2.66, 0.47, 0.3];

impl Family for LampPost {
    family_basics!(
        "village:lamp-post",
        "lamp-post",
        LAMP_PARAMS,
        LAMP_STATES,
        2
    );

    fn footprint(&self, _request: &ThingRequest) -> [f64; 3] {
        Self::extent().size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let _ = Params::of(request, LAMP_PARAMS, self.id())?;
        request.check_states(LAMP_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let lit = request.state_of(LAMP_STATES, "lit") == "on";
        let [top, arm_y, reach, tall] = LAMP;
        let bevel = if merged { 1 } else { 2 };
        let footing = rounded([-0.18, 0.0, -0.18], [0.18, 0.3, 0.18], 0.02, bevel);
        let post = rounded([-0.06, 0.29, -0.06], [0.06, top, 0.06], 0.01, 1);
        let cap = Geometry::hull([
            [-0.075, top - 0.005, -0.075],
            [0.075, top - 0.005, -0.075],
            [0.075, top - 0.005, 0.075],
            [-0.075, top - 0.005, 0.075],
            [-0.075, top + 0.02, -0.075],
            [0.075, top + 0.02, -0.075],
            [0.075, top + 0.02, 0.075],
            [-0.075, top + 0.02, 0.075],
            [0.0, top + 0.09, 0.0],
        ]);
        // The arm: a flat bar out from the post's face, a stay under it and a scroll between.
        let wire = if merged { 6 } else { 8 };
        let arm = Geometry::loft([
            ashlar::LoftStation::frame(
                [0.0, arm_y, 0.05],
                [0.0, 0.0, 1.0],
                [0.0, 1.0, 0.0],
                Profile2D::rounded_rect([0.012, 0.03], 0.003, 1),
            ),
            ashlar::LoftStation::frame(
                [0.0, arm_y, reach + 0.03],
                [0.0, 0.0, 1.0],
                [0.0, 1.0, 0.0],
                Profile2D::rounded_rect([0.012, 0.024], 0.003, 1),
            ),
        ]);
        let stay = pole(
            [0.0, arm_y - 0.25, 0.055],
            [0.0, arm_y - 0.012, 0.36],
            0.007,
            0.007,
            wire,
        );
        let scroll: Vec<[f64; 3]> = (0..14)
            .map(|k| {
                let a = TAU * f64::from(k) / 14.0;
                [0.0, arm_y - 0.075 + 0.055 * a.sin(), 0.17 + 0.055 * a.cos()]
            })
            .collect();
        let scroll =
            Geometry::sweep_curve_closed(Profile2D::circle(0.005, wire), Spine3D::polyline(scroll));
        let hook = pole(
            [0.0, arm_y - 0.012, reach],
            [0.0, arm_y - 0.045, reach],
            0.004,
            0.004,
            6,
        );
        let mut iron = vec![arm, stay, hook];
        if !merged {
            iron.push(scroll);
        }
        if !merged {
            for y in [arm_y, arm_y - 0.25] {
                iron.push(shapes::nail([0.0, y, 0.06], [0.0, 0.0, 1.0], 0.007));
            }
        }
        let mut part = Part::builder("village:lamp-post")
            .element(fine(
                Element::new("footing", footing, "dressed_stone")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
                class,
            ))
            .element(fine(
                super::outdoors::upright(Element::new("post", post.union(cap), "weathered"))
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
                class,
            ))
            .element(fine(
                Element::new("arm", join(iron), "iron").uv(UvMode::Box),
                class,
            ));
        // The lantern, its ring on the hook.
        let base = arm_y - 0.045 + 0.003 - tall;
        for (id, geometry, slot) in shapes::lantern(tall, lit) {
            if merged && ["candle", "pins", "ring"].contains(&id.as_str()) {
                continue;
            }
            let slot = if slot == "lamp" { "light" } else { slot };
            let element = Element::new(
                format!("lantern-{id}"),
                moved(geometry, Pose::at([0.0, base, reach])),
                slot,
            )
            .uv(UvMode::Box);
            part = part.element(if slot == "light" {
                element.far()
            } else {
                fine(element, class)
            });
        }
        let lantern_box = cube(
            [-0.065, base, reach - 0.065],
            [0.065, base + tall * 0.9, reach + 0.065],
        );
        part = part
            .element(middle(
                Element::new(
                    "lamp-light",
                    join([
                        cube([-0.18, 0.0, -0.18], [0.18, 0.3, 0.18]),
                        cube([-0.06, 0.3, -0.06], [0.06, top + 0.05, 0.06]),
                        cube(
                            [-0.006, arm_y - 0.015, 0.06],
                            [0.006, arm_y + 0.015, reach + 0.03],
                        ),
                    ]),
                    "weathered",
                ),
                class,
            ))
            .element(middle(
                Element::new("lantern-light", lantern_box.clone(), "cast_iron"),
                class,
            ))
            .element(coarse(
                Element::new(
                    "lamp-far",
                    join([cube([-0.1, 0.0, -0.1], [0.1, top, 0.1]), lantern_box]),
                    "weathered",
                ),
                class,
            ));
        finish(
            self,
            part,
            &Self::extent(),
            &["lamp-post", "light"],
            &[],
            request,
        )
    }
}

impl LampPost {
    fn extent() -> Extent {
        let mut e = Extent::new();
        e.add_box([-0.18, 0.0, -0.18], [0.18, LAMP[0] + 0.09, LAMP[2] + 0.071]);
        e
    }
}

// ---------------------------------------------------------------------------------------------
// The notice board.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:notice-board`: a boarded panel between two posts under a pent roof, with
    /// papers pinned to it, their corners curling.
    NoticeBoard,
    ThingClass::furniture()
);

const NOTICE_PARAMS: &[ParamSpec] = &[DETAIL];

const NOTICE_STATES: &[StateSpec] = states!("papers", ["posted", "bare"], "posted");

/// The posts' X, the board's foot and head, and its face's Z.
const NOTICE: [f64; 4] = [0.55, 0.95, 1.68, 0.067];
/// The roof's half-width, its fall and its board's run.
const NOTICE_ROOF: [f64; 3] = [0.65, 0.3, 0.2];

/// A sheet of paper `size` wide and tall, centred on `at` on the face, turned `turn` about
/// the face's normal, its lower corner on `curl`'s side lifted off it.
fn paper(size: [f64; 2], at: [f64; 2], turn: f64, curl: f64, z: f64, merged: bool) -> Geometry {
    let (columns, rows) = if merged { (3_u32, 3_u32) } else { (5, 6) };
    let (s, c) = turn.sin_cos();
    let mut points = Vec::new();
    for j in 0..rows {
        let v = f64::from(j) / f64::from(rows - 1);
        for i in 0..columns {
            let u = f64::from(i) / f64::from(columns - 1);
            let (x, y) = ((u - 0.5) * size[0], (0.5 - v) * size[1]);
            // The curl lifts the corner `curl` points at, more toward its tip.
            let corner = if curl > 0.0 { u } else { 1.0 - u };
            let lift = 0.018 * (corner * v).powi(3);
            points.push([
                at[0] + x * c - y * s,
                at[1] + x * s + y * c,
                z + 0.0012 + lift,
            ]);
        }
    }
    Geometry::grid(points, columns, GridBack::Thickness(0.0006))
}

impl Family for NoticeBoard {
    family_basics!(
        "village:notice-board",
        "notice-board",
        NOTICE_PARAMS,
        NOTICE_STATES,
        2
    );

    fn footprint(&self, _request: &ThingRequest) -> [f64; 3] {
        Self::extent().size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let _ = Params::of(request, NOTICE_PARAMS, self.id())?;
        request.check_states(NOTICE_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let [px, foot, head, face] = NOTICE;
        let bevel = if merged { 1 } else { 2 };
        let mut wood = Vec::new();
        let posts: Vec<Geometry> = [-px, px]
            .into_iter()
            .map(|x| {
                rounded(
                    [x - 0.045, 0.0, -0.045],
                    [x + 0.045, 2.0, 0.045],
                    0.008,
                    bevel,
                )
            })
            .collect();
        // Two rails between the posts, and the boards on them with gaps between.
        for y in [foot + 0.08, head - 0.1] {
            wood.push(rounded([-px, y, 0.0], [px, y + 0.06, 0.045], 0.005, bevel));
        }
        let boards = 5;
        let pitch = (head - foot) / f64::from(boards);
        for k in 0..boards {
            let y0 = foot + pitch * f64::from(k);
            wood.push(rounded(
                [-0.5, y0 + 0.003, 0.044],
                [0.5, y0 + pitch - 0.003, face],
                0.004,
                bevel,
            ));
        }
        // The pent roof: two overlapping boards falling to the front.
        let [rw, _, run] = NOTICE_ROOF;
        let mut roof = Vec::new();
        for k in 0..2 {
            roof.push(Geometry::rounded_box([2.0 * rw, 0.02, run], 0.003, 1).placed(roof_pose(k)));
        }
        let mut part = Part::builder("village:notice-board")
            .element(fine(
                super::outdoors::upright(Element::new("posts", join(posts), "weathered"))
                    .collision(Collision::Bounds),
                class,
            ))
            .element(fine(
                Element::new("board", join(wood), "weathered").uv(UvMode::Box),
                class,
            ))
            .element(fine(
                Element::new("roof", join(roof), "weathered").uv(UvMode::Box),
                class,
            ));
        if request.state_of(NOTICE_STATES, "papers") == "posted" {
            let mut rng: SplitMix64 = request.stream("papers");
            let count = 4 + rng.next_u64() % 4;
            let mut sheets = Vec::new();
            let mut pins = Vec::new();
            for k in 0..count {
                let size = [rng.range(0.15, 0.21), rng.range(0.2, 0.3)];
                let slot_x = -0.38
                    + 0.76 * (f64::from(u32::try_from(k).unwrap_or(0)) + 0.5)
                        / f64::from(u32::try_from(count).unwrap_or(1));
                let at = [
                    slot_x + rng.range(-0.03, 0.03),
                    (foot + head) * 0.5 + rng.range(-0.15, 0.15),
                ];
                let turn = rng.range(-6.0, 6.0).to_radians();
                let curl = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
                sheets.push(paper(size, at, turn, curl, face, merged));
                let (s, c) = turn.sin_cos();
                let top = [at[0] - size[1] * 0.42 * s, at[1] + size[1] * 0.42 * c];
                pins.push(shapes::nail(
                    [top[0], top[1], face + 0.0018],
                    [0.0, 0.0, 1.0],
                    0.0045,
                ));
            }
            part = part
                .element(fine(
                    Element::new("papers", join(sheets), "parchment").uv(UvMode::Box),
                    class,
                ))
                .element(fine(
                    Element::new("pins", join(pins), "iron").uv(UvMode::Box),
                    class,
                ));
        }
        part = part
            .element(middle(
                Element::new(
                    "notice-light",
                    join([
                        cube([-px - 0.045, 0.0, -0.045], [-px + 0.045, 2.0, 0.045]),
                        cube([px - 0.045, 0.0, -0.045], [px + 0.045, 2.0, 0.045]),
                        cube([-0.5, foot, 0.0], [0.5, head, face]),
                        cube([-rw, 2.0, -0.1], [rw, 2.1, 0.2]),
                    ]),
                    "weathered",
                ),
                class,
            ))
            .element(coarse(
                Element::new(
                    "notice-far",
                    join([
                        cube([-px - 0.045, 0.0, -0.045], [px + 0.045, 2.05, 0.045]),
                        cube([-0.5, foot, 0.04], [0.5, head, face]),
                    ]),
                    "weathered",
                ),
                class,
            ));
        finish(self, part, &Self::extent(), &["notice-board"], &[], request)
    }
}

/// The pose of the roof's board `k`: the first at the back, the second lapping over it and on
/// down the fall.
fn roof_pose(k: u32) -> Pose {
    let [rw, fall, run] = NOTICE_ROOF;
    let down = rot_x(fall) * DVec3::Z;
    let up = rot_x(fall) * DVec3::Y;
    let origin = DVec3::new(-rw, 2.035, -0.12)
        + down * (f64::from(k) * (run - 0.03))
        + up * (f64::from(k) * 0.012);
    Pose::at(origin.to_array()).rotated(rot_x(fall))
}

impl NoticeBoard {
    /// The posts, the boards and the roof boards' corners.
    fn extent() -> Extent {
        let [rw, fall, run] = NOTICE_ROOF;
        let mut e = Extent::new();
        e.add_box(
            [-NOTICE[0] - 0.045, 0.0, -0.045],
            [NOTICE[0] + 0.045, 2.0, NOTICE[3] + 0.02],
        );
        let _ = fall;
        for k in 0..2 {
            let pose = roof_pose(k);
            for x in [0.0, 2.0 * rw] {
                for y in [0.0, 0.02] {
                    for z in [0.0, run] {
                        e.add(pose.transform_point(DVec3::new(x, y, z)).to_array());
                    }
                }
            }
        }
        e
    }
}
