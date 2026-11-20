//! Beds: `village:bed`, an oak bedstead made up with a sheet, a wool blanket and pillows,
//! and `scifi:bunk`, a moulded bunk or sleep pod with a thermal blanket.
//!
//! The bedding is the point of these. The mattress and the pillows are cushions: a crown,
//! a seam, ears pinched at a pillow's corners, button tufts in a mattress, a dent where a
//! head lay. The sheet and the blanket are draped at cook time over what they fall on: the
//! mattress, the rails and the boards. A made blanket is laid flat with the sheet turned
//! down over its head; a slept-in one starts folded back across the bed and rucked, and
//! falls in a heap toward the foot. All of it hangs inside the bed's footprint and out of
//! its mattress and rails, measured on the cloth as made. The frame is joinery: rounded posts,
//! rails and boards, a frame-and-panel headboard or turned finials, the post tops in end
//! grain.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a family's names are literals"
)]

use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    Collision, Element, FaceSlots, Geometry, Part, Pose, Socket, SocketSurface, UvMode,
    ValidationError,
};
use ashlar_cloth::{
    ClothSpec, Collider, CushionSpec, Dent, Draped, Fold, Pin, Rumple, cushion, drape,
};
use ashlar_things::{Family, ParamRange, ParamSpec, StateSpec, Thing, ThingClass, ThingRequest};

use super::{Params, coarse, cube, fine, meta, rounded, tiers, union};

/// The families of this module.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![Arc::new(Bed::new()), Arc::new(Bunk::new())]
}

/// A post's side.
const POST: f64 = 0.08;
/// A rail's thickness.
const RAIL: f64 = 0.045;
/// Where the rails' tops are: the mattress lies on them.
const RAIL_TOP: f64 = 0.36;
/// How far a rail's outer face stands in from the posts': the sheet and a quilt hang in
/// that room, side by side, inside the bed's footprint.
const RAIL_IN: f64 = 0.045;
/// Where the mattress lies: on the rails and the slats between them.
const DECK: f64 = RAIL_TOP;
/// The mattress's height.
const MATTRESS: f64 = 0.20;

/// `village:bed`: an oak bed, made, slept in or stripped.
pub struct Bed {
    class: ThingClass,
}

impl Bed {
    /// The family.
    #[must_use]
    pub fn new() -> Self {
        Self {
            class: ThingClass::furniture(),
        }
    }
}

impl Default for Bed {
    fn default() -> Self {
        Self::new()
    }
}

const BED_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.9, 1.6]),
        doc: "side to side, metres",
    },
    ParamSpec {
        name: "length",
        range: ParamRange::Float([1.95, 2.12]),
        doc: "head to foot, metres",
    },
    ParamSpec {
        name: "frame",
        range: ParamRange::Choice(&["board", "posted", "panel"]),
        doc: "plain boards, posts with turned finials, or a frame-and-panel headboard",
    },
    ParamSpec {
        name: "head",
        range: ParamRange::Float([0.7, 1.1]),
        doc: "the headboard's height, metres",
    },
    ParamSpec {
        name: "pillows",
        range: ParamRange::Int([1, 2]),
        doc: "drawn as two over 1.2 m wide",
    },
    ParamSpec {
        name: "blanket",
        range: ParamRange::Choice(&["wool", "quilt"]),
        doc: "a wool blanket, or a thicker, stiffer quilt",
    },
];

const BED_STATES: &[StateSpec] = &[
    StateSpec {
        name: "bedding",
        values: &["made", "slept-in", "stripped"],
        default: "made",
    },
    StateSpec {
        name: "turn",
        values: &[],
        default: "0.32",
    },
];

/// A bed's resolved shape.
#[derive(Clone, Debug)]
struct BedShape {
    width: f64,
    length: f64,
    frame: String,
    head: f64,
    pillows: u32,
    quilt: bool,
    bedding: String,
    turn: f64,
    seed: u64,
    indigo: bool,
}

impl BedShape {
    fn of(request: &ThingRequest, params: &Params) -> Self {
        let set = |name: &str| request.params.contains_key(name);
        let width = params.float("width");
        let pillows = if set("pillows") {
            u32::try_from(params.int("pillows")).unwrap_or(1)
        } else if width > 1.2 {
            2
        } else {
            1
        };
        Self {
            width,
            length: params.float("length"),
            frame: params.choice("frame").to_owned(),
            head: params.float("head"),
            pillows,
            quilt: params.choice("blanket") == "quilt",
            bedding: request
                .state
                .get("bedding")
                .cloned()
                .unwrap_or_else(|| "made".into()),
            turn: request
                .state
                .get("turn")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.32)
                .clamp(0.25, 0.45),
            seed: request.seed,
            indigo: request.stream("blanket-colour").chance(0.5),
        }
    }

    fn footprint(&self) -> [f64; 3] {
        [self.width, self.head, self.length]
    }

    /// The footboard's height, over the mattress so a blanket tucks against it.
    fn foot(&self) -> f64 {
        0.68_f64.min(self.head - 0.04)
    }

    /// The mattress's plan: half its width, and its head and foot. It is as wide as the
    /// rails, so the bedding hangs straight down past them, inside the posts.
    fn mattress(&self) -> (f64, f64, f64) {
        (
            self.width * 0.5 - RAIL_IN + 0.002,
            POST + 0.012,
            self.length - POST - 0.012,
        )
    }
}

/// The posts of a village bed, with their finials when it has them.
fn bed_posts(shape: &BedShape, segments: u32, detail: bool) -> Geometry {
    let (w, l, head) = (shape.width, shape.length, shape.head);
    let foot = shape.foot();
    let r = 0.006;
    let mut solids = Vec::new();
    let finial = shape.frame == "posted";
    for (x, z, top) in [
        (-w * 0.5, 0.0, head),
        (w * 0.5 - POST, 0.0, head),
        (-w * 0.5, l - POST, foot),
        (w * 0.5 - POST, l - POST, foot),
    ] {
        let top = if finial && detail { top - 0.09 } else { top };
        solids.push(rounded([x, 0.0, z], [x + POST, top, z + POST], r, segments));
        if finial && detail {
            // A turned finial: a neck, a ball and a button.
            let profile = vec![
                [0.0, 0.0],
                [0.028, 0.0],
                [0.022, 0.012],
                [0.016, 0.022],
                [0.024, 0.036],
                [0.032, 0.052],
                [0.030, 0.064],
                [0.022, 0.074],
                [0.012, 0.082],
                [0.006, 0.088],
                [0.0, 0.09],
            ];
            solids.push(Geometry::revolve(profile, 24).placed(Pose::at([
                x + POST * 0.5,
                top - 0.002,
                z + POST * 0.5,
            ])));
        }
    }
    Geometry::union_all(solids)
}

/// The rest of a village bed's frame: rails, ledgers and deck, head and foot boards.
fn bed_frame(shape: &BedShape, segments: u32, detail: bool) -> Geometry {
    let (w, l, head) = (shape.width, shape.length, shape.head);
    let foot = shape.foot();
    let r = 0.006;
    let mut solids = Vec::new();
    // Side rails, sunk into the posts.
    for x in [-w * 0.5 + RAIL_IN, w * 0.5 - RAIL_IN - RAIL] {
        solids.push(rounded(
            [x, RAIL_TOP - 0.16, POST - 0.01],
            [x + RAIL, RAIL_TOP, l - POST + 0.01],
            r,
            segments,
        ));
    }
    // Slats between the rails, a little under their tops.
    solids.push(cube(
        [-w * 0.5 + RAIL_IN + 0.02, DECK - 0.024, POST + 0.005],
        [w * 0.5 - RAIL_IN - 0.02, DECK - 0.004, l - POST - 0.005],
    ));
    // Head and foot boards between the posts.
    let board = |z: f64, y0: f64, y1: f64| -> Vec<Geometry> {
        let mut parts = Vec::new();
        if shape.frame == "panel" && detail && y1 - y0 > 0.2 {
            // Frame and panel: rails top and bottom, stiles each side, a panel set back.
            let (x0, x1) = (-w * 0.5 + POST - 0.01, w * 0.5 - POST + 0.01);
            let t = 0.045;
            let rail = 0.07;
            parts.push(rounded([x0, y0, z], [x1, y0 + rail, z + t], r, segments));
            parts.push(rounded([x0, y1 - rail, z], [x1, y1, z + t], r, segments));
            let middle = (x0 + x1) * 0.5;
            parts.push(rounded(
                [middle - 0.035, y0 + rail - 0.01, z],
                [middle + 0.035, y1 - rail + 0.01, z + t],
                r,
                segments,
            ));
            // Two panels, 6 mm back from the frame's faces, in grooves.
            for (a, b) in [(x0 + 0.005, middle - 0.03), (middle + 0.03, x1 - 0.005)] {
                parts.push(rounded(
                    [a, y0 + rail - 0.012, z + 0.006],
                    [b, y1 - rail + 0.012, z + t - 0.006],
                    0.003,
                    segments,
                ));
            }
        } else {
            parts.push(rounded(
                [-w * 0.5 + POST - 0.01, y0, z],
                [w * 0.5 - POST + 0.01, y1, z + 0.04],
                r,
                segments,
            ));
        }
        parts
    };
    solids.extend(board(0.02, RAIL_TOP - 0.12, head - 0.06));
    solids.extend(board(l - POST + 0.02, RAIL_TOP - 0.12, foot - 0.04));
    Geometry::union_all(solids)
}

/// The mattress cushion, placed on the deck, and its seam path in the bed's frame.
fn mattress(
    shape: &BedShape,
    resolution: f64,
) -> Result<(Geometry, Vec<[f64; 3]>), ValidationError> {
    let (half, z0, z1) = shape.mattress();
    let size = [half * 2.0, z1 - z0];
    // Button tufts on a 30 cm grid.
    let mut tufts = Vec::new();
    let (nx, nz) = (
        (size[0] / 0.3).floor().max(1.0),
        (size[1] / 0.3).floor().max(1.0),
    );
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a handful"
    )]
    let (nx, nz) = (nx as u32, nz as u32);
    for i in 1..nx {
        for j in 1..nz {
            tufts.push([
                -size[0] * 0.5 + size[0] * f64::from(i) / f64::from(nx),
                -size[1] * 0.5 + size[1] * f64::from(j) / f64::from(nz),
            ]);
        }
    }
    let mut dents = Vec::new();
    if shape.bedding == "slept-in" {
        // Where the sleeper lay: shoulders and hips, a little off the middle.
        let side = if shape.seed.is_multiple_of(2) {
            -0.12
        } else {
            0.12
        };
        dents.push(Dent {
            at: [side * size[0], -size[1] * 0.18],
            radius: 0.28,
            depth: 0.03,
        });
        dents.push(Dent {
            at: [side * size[0], size[1] * 0.08],
            radius: 0.24,
            depth: 0.025,
        });
    }
    let spec = CushionSpec {
        size,
        corner: 0.05,
        height: MATTRESS,
        edge: MATTRESS * 0.85,
        fullness: 0.9,
        pinch: 0.0,
        dents,
        tufts,
        tuft_depth: 0.012,
        slump: 0.0,
        resolution,
        wrinkle: 0.0,
        seed: shape.seed,
    };
    let (geometry, seam) = cushion(&spec)?;
    // The bottom is crowned as the top is, so it sinks a centimetre into the deck.
    let at = Pose::at([0.0, DECK - 0.01, (z0 + z1) * 0.5]);
    let seam = seam
        .into_iter()
        .map(|p| at.transform_point(DVec3::from_array(p)).to_array())
        .collect();
    Ok((geometry.placed(at), seam))
}

/// A piping cord round the seam: a closed sweep of a hexagon 6 mm across along every
/// `step`th point of the seam path.
fn piping(seam: &[[f64; 3]], step: usize) -> Geometry {
    let path: Vec<[f64; 3]> = seam.iter().step_by(step.max(1)).copied().collect();
    let section: Vec<[f64; 2]> = (0..6)
        .map(|k| {
            let a = PI * 2.0 * f64::from(k) / 6.0;
            [0.003 * a.cos(), 0.003 * a.sin()]
        })
        .collect();
    Geometry::sweep_closed(section, path)
}

/// The mattress as the cloth falls on it: a box with rounded edges of the crown's height.
fn mattress_collider(shape: &BedShape, grow: f64) -> Collider {
    let (half, z0, z1) = shape.mattress();
    let top = DECK - 0.01 + MATTRESS;
    Collider::RoundBox {
        pose: Pose::at([0.0, (DECK + top) * 0.5, (z0 + z1) * 0.5]),
        half: [
            half + grow,
            (top - DECK) * 0.5 + grow,
            (z1 - z0) * 0.5 + grow,
        ],
        rounding: 0.04,
    }
}

/// What else the bedding falls on: the rails, the boards and the floor.
fn frame_colliders(shape: &BedShape, grow: f64) -> Vec<Collider> {
    let (w, l) = (shape.width, shape.length);
    let foot = shape.foot();
    let mut colliders = Vec::new();
    // A layer over the sheet falls on the rails grown by the sheet's thickness, so the two
    // never rest on one plane.
    for x in [
        -w * 0.5 + RAIL_IN + RAIL * 0.5,
        w * 0.5 - RAIL_IN - RAIL * 0.5,
    ] {
        colliders.push(Collider::RoundBox {
            pose: Pose::at([x, RAIL_TOP - 0.08, l * 0.5]),
            half: [RAIL * 0.5 + grow, 0.08 + grow, l * 0.5 - POST],
            rounding: 0.006 + grow,
        });
    }
    colliders.push(Collider::RoundBox {
        pose: Pose::at([0.0, (RAIL_TOP + foot) * 0.5 - 0.06, l - POST * 0.5]),
        half: [w * 0.5, (foot - RAIL_TOP) * 0.5 + 0.06, POST * 0.5],
        rounding: 0.006,
    });
    colliders.push(Collider::RoundBox {
        pose: Pose::at([0.0, shape.head * 0.5, POST * 0.5]),
        half: [w * 0.5, shape.head * 0.5, POST * 0.5],
        rounding: 0.006,
    });
    colliders.push(Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    // The footprint's foot and head: cloth hangs inside them.
    for (point, normal) in [
        ([0.0, 0.0, l], [0.0, 0.0, -1.0]),
        ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ] {
        colliders.push(Collider::Plane { point, normal });
    }
    // The sides have no wall. A sheet starts flat and wider than the bed, so a plane there
    // would throw it, and a wall low enough that a falling flap's tip clears its top never
    // reaches a hang: the bedding ends alongside the mattress. The rails stand far enough
    // in that a sheet and a quilt hang side by side inside the footprint, and a drape that
    // still passes a side is refused for the next one.
    colliders
}

/// What a drape must keep to once solved, before a family takes it.
struct Fit {
    /// Half the bed's footprint across: no point of the made cloth, front or back, passes it.
    half: f64,
    /// The most a front point past the footprint's side may be pressed back to it, metres;
    /// zero presses none. A stiff blanket's hem stands a few millimetres off the bed as it
    /// settles, and pressing that in is a smaller change than another drape.
    press: f64,
    /// Solids the made cloth keeps off, unturned boxes, and the least it keeps off each.
    solids: Vec<(Collider, f64)>,
}

impl Fit {
    /// No bounds: the bunk's cloth, which its footprint test holds.
    fn open() -> Self {
        Self {
            half: f64::INFINITY,
            press: 0.0,
            solids: Vec::new(),
        }
    }

    /// A bed's sheet: inside the footprint, out of the mattress and the rails by no more
    /// than the half millimetre the solver allows a 2 mm sheet.
    fn sheet(shape: &BedShape) -> Self {
        let mut solids = vec![(mattress_collider(shape, 0.0), -0.0005)];
        solids.extend(
            frame_colliders(shape, 0.0)
                .into_iter()
                .take(2)
                .map(|rail| (rail, -0.0005)),
        );
        Self {
            half: shape.width * 0.5,
            press: 0.0,
            solids,
        }
    }

    /// A bed's blanket: as the sheet, a sheet's thickness off the mattress, which the sheet
    /// covers, and its hem pressed in at most a centimetre.
    fn blanket(shape: &BedShape) -> Self {
        let mut fit = Self::sheet(shape);
        fit.solids[0].1 = SHEET - 0.0005;
        fit.press = 0.01;
        fit
    }
}

/// The thickness of a bed's sheet.
const SHEET: f64 = 0.002;

/// How far `p` stands outside `collider`, negative inside: unturned boxes only, anything
/// else is never in the way.
fn outside(collider: &Collider, p: DVec3) -> f64 {
    let Collider::RoundBox {
        pose,
        half,
        rounding,
    } = collider
    else {
        return f64::INFINITY;
    };
    let q = (p - pose.translation).abs() - (DVec3::from_array(*half) - *rounding);
    q.max(DVec3::ZERO).length() + q.max_element().min(0.0) - rounding
}

/// The first of `specs` the solver drapes within its limits and that keeps to `fit`, tried
/// in order: a family asks for the rucked, folded drape it wants first and falls back to
/// quieter ones, so a seed whose rumple tangles still makes a bed. Deterministic, as each
/// drape is.
fn first_drape(fit: &Fit, specs: Vec<ClothSpec>) -> Result<Draped, ValidationError> {
    let mut last = None;
    for spec in specs {
        match drape(&spec).and_then(|draped| solid(draped, fit)) {
            Ok(draped) => return Ok(draped),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| super::refused("cloth", "no drape was asked for")))
}

/// The drape, if it keeps to `fit` and its thickened sheet does not pass through itself:
/// the kernel refuses a sheet through itself, and a bed's cloth hangs inside its footprint
/// and out of its frame, so a family tries its next drape instead. A front point the fit
/// lets it press is pressed first, and everything after is measured on the cloth as made,
/// so nothing the solver reported is taken on trust past a change to its points.
fn solid(mut draped: Draped, fit: &Fit) -> Result<Draped, ValidationError> {
    let side = fit.half - 0.0005;
    for p in &mut draped.points {
        let over = p[0].abs() - side;
        if over > fit.press {
            return Err(super::refused(
                "cloth",
                format!(
                    "the cloth hangs {over:.4} m past the bed's side at y {:.3} z {:.3}",
                    p[1], p[2]
                ),
            ));
        }
        if over > 0.0 {
            p[0] = side.copysign(p[0]);
        }
    }
    let mesh = ashlar::grid::tessellate(
        &draped.points,
        draped.columns,
        &draped.uvs,
        &ashlar::GridBack::Thickness(draped.thickness),
        45.0,
    )
    .map_err(|reason| super::refused("cloth", reason))?;
    for p in &mesh.positions {
        if p.x.abs() > fit.half + 0.0005 {
            return Err(super::refused(
                "cloth",
                format!("the cloth's back passes the bed's side at {p}"),
            ));
        }
        for (k, (collider, clear)) in fit.solids.iter().enumerate() {
            let gap = outside(collider, *p);
            if gap < *clear {
                return Err(super::refused(
                    "cloth",
                    format!("the cloth is {gap:.4} m off solid {k} at {p}, under {clear:.4}"),
                ));
            }
        }
    }
    match ashlar::grid::crossing_triangles(&mesh.positions, &mesh.indices) {
        None => Ok(draped),
        Some((a, b)) => Err(super::refused(
            "cloth",
            format!("the thickened sheet passes through itself at triangles {a} and {b}"),
        )),
    }
}

/// Where the made blanket's head edge lies and the sheet turns down over it, metres from
/// the head.
fn fold_at(shape: &BedShape) -> f64 {
    let (_, z0, _) = shape.mattress();
    z0 + 0.5
}

/// The sheet: a drape over the mattress. Made, it is laid straight and falls over the
/// mattress's sides; slept in, it starts rucked, a quarter metre up and turned.
fn sheet(shape: &BedShape) -> Result<Draped, ValidationError> {
    let (half, z0, z1) = shape.mattress();
    // Every start lies clear of the head and foot boards: a particle that starts inside a
    // collider is thrown out of it and stretches the sheet.
    let slept = shape.bedding == "slept-in";
    let size = [half * 2.0 + 0.2, z1 - z0 - if slept { 0.24 } else { 0.012 }];
    let top = DECK - 0.01 + MATTRESS;
    let start = if slept {
        // Turned a little, its near corner kept clear of the headboard as it swings.
        Pose::at([-size[0] * 0.5 + 0.05, top + 0.12, z0 + 0.06])
            .rotated(DQuat::from_rotation_y(-0.08))
    } else {
        Pose::at([-size[0] * 0.5, top + 0.02, z0 + 0.006])
    };
    let mut colliders = vec![mattress_collider(shape, 0.0)];
    colliders.extend(frame_colliders(shape, 0.0));
    let spec = ClothSpec {
        size,
        spacing: 0.08,
        start,
        colliders,
        thickness: SHEET,
        bend: 1e-3,
        friction: 0.7,
        rumple: slept.then_some(Rumple {
            amplitude: 0.03,
            wavelength: 0.3,
        }),
        steps: 260,
        iterations: 14,
        seed: shape.seed,
        ..ClothSpec::default()
    };
    let quieter = |amplitude: f64| ClothSpec {
        rumple: (amplitude > 0.0).then_some(Rumple {
            amplitude,
            wavelength: 0.3,
        }),
        steps: 320,
        ..spec.clone()
    };
    let laid = Pose::at([-size[0] * 0.5, top + 0.02, z0 + 0.006]);
    first_drape(
        &Fit::sheet(shape),
        vec![
            spec.clone(),
            quieter(0.015),
            ClothSpec {
                bend: spec.bend * 3.0,
                ..quieter(0.015)
            },
            quieter(0.0),
            ClothSpec {
                start: laid,
                rumple: Some(Rumple {
                    amplitude: 0.01,
                    wavelength: 0.3,
                }),
                ..quieter(0.0)
            },
            ClothSpec {
                start: laid,
                ..quieter(0.0)
            },
        ],
    )
}

/// The blanket: made, laid flat from the turn-down to past the foot; slept in, folded back across the bed on a slant, rucked, falling toward the foot.
fn blanket(shape: &BedShape) -> Result<Draped, ValidationError> {
    // The longest overhang that hangs inside the footprint: a stiff wool blanket stands off
    // the mattress's side as it falls, and how far is the drape's to say.
    let mut last = None;
    for overhang in [0.2, 0.12] {
        match blanket_hanging(shape, overhang) {
            Ok(draped) => return Ok(draped),
            Err(error) => last = Some(error),
        }
    }
    Err(last.expect("an overhang was tried"))
}

/// The blanket hanging `overhang` past each side of the mattress.
fn blanket_hanging(shape: &BedShape, overhang: f64) -> Result<Draped, ValidationError> {
    let (half, _, z1) = shape.mattress();
    let slept = shape.bedding == "slept-in";
    let (thickness, bend) = if shape.quilt {
        (0.012, 6e-3)
    } else {
        (0.008, 4e-3)
    };
    let fold = fold_at(shape);
    let turn = shape.turn;
    let head = fold - turn;
    // Made, its head edge lies where the sheet turns down over it; slept in, it starts a
    // third of a metre down the bed, so the sheet shows above it.
    let start_z = if slept { head + 0.35 } else { fold };
    let size = [half * 2.0 + overhang * 2.0, z1 - 0.006 - start_z];
    let top = DECK - 0.01 + MATTRESS + 0.004;
    let mut colliders = vec![mattress_collider(shape, 0.004)];
    colliders.extend(frame_colliders(shape, 0.003));
    let (start, folds, rumple) = if slept {
        // Thrown back toward the foot: its head half turned over on a slant, rucked.
        let a = [0.0, size[1] * 0.38];
        (
            Pose::at([-size[0] * 0.5, top + 0.05, start_z]),
            vec![Fold {
                through: a,
                direction: [1.0, 0.14],
                gap: 0.03,
            }],
            Some(Rumple {
                amplitude: 0.03,
                wavelength: 0.35,
            }),
        )
    } else {
        // Laid flat, not turned down: a blanket folded over its own head holds the turned
        // layer 2.5 cm off the one under it, so its sides stand out past the bed as a stiff
        // wing four to six centimetres wide and never fall inside the footprint. The sheet
        // turns down over the blanket's head instead, as a made bed's does.
        (
            Pose::at([-size[0] * 0.5, top + 0.02, start_z]),
            Vec::new(),
            Some(Rumple {
                amplitude: 0.006,
                wavelength: 0.3,
            }),
        )
    };
    let spec = ClothSpec {
        size,
        spacing: 0.05,
        start,
        folds,
        colliders,
        thickness,
        bend,
        friction: 0.6,
        rumple,
        steps: 240,
        iterations: 16,
        seed: shape.seed.wrapping_add(1),
        ..ClothSpec::default()
    };
    let calmer = |amplitude: f64, steps: u32| ClothSpec {
        rumple: (amplitude > 0.0).then_some(Rumple {
            amplitude,
            wavelength: 0.4,
        }),
        steps,
        ..spec.clone()
    };
    let stiffer = |spec: ClothSpec| ClothSpec {
        bend: spec.bend * 2.0,
        folds: spec
            .folds
            .iter()
            .map(|fold| Fold {
                gap: fold.gap * 1.6,
                ..*fold
            })
            .collect(),
        ..spec
    };
    first_drape(
        &Fit::blanket(shape),
        vec![
            spec.clone(),
            calmer(0.02, 300),
            stiffer(spec.clone()),
            stiffer(calmer(0.0, 360)),
            ClothSpec {
                folds: Vec::new(),
                ..calmer(0.02, 300)
            },
            ClothSpec {
                folds: Vec::new(),
                ..calmer(0.0, 300)
            },
        ],
    )
}

/// The sheet turned down over the made blanket's head: a strip of it folded once, its crease
/// on the blanket's head edge, lying on the blanket there. The turn state sets how deep.
fn turnover(shape: &BedShape) -> Result<Draped, ValidationError> {
    let (half, _, _) = shape.mattress();
    let fold = fold_at(shape);
    let top = DECK - 0.01 + MATTRESS;
    let depth = shape.turn - 0.12;
    let size = [half * 2.0 + 0.04, depth * 2.0 + 0.04];
    // The blanket lies on the mattress grown 4 mm; the strip lies a millimetre over it.
    let blanket = if shape.quilt { 0.012 } else { 0.008 };
    let spec = ClothSpec {
        size,
        spacing: 0.06,
        start: Pose::at([-size[0] * 0.5, top + 0.07, fold - depth]),
        folds: vec![Fold {
            through: [0.0, depth],
            direction: [1.0, 0.0],
            gap: 0.012,
        }],
        colliders: vec![mattress_collider(shape, 0.004 + blanket + 0.001)],
        thickness: 0.002,
        bend: 1e-3,
        friction: 0.8,
        steps: 200,
        iterations: 14,
        seed: shape.seed.wrapping_add(3),
        ..ClothSpec::default()
    };
    first_drape(
        &Fit {
            solids: Vec::new(),
            ..Fit::sheet(shape)
        },
        vec![
            spec.clone(),
            ClothSpec {
                folds: Vec::new(),
                size: [size[0], depth + 0.02],
                start: Pose::at([-size[0] * 0.5, top + 0.07, fold]),
                ..spec
            },
        ],
    )
}

/// The pillows: one or two side by side at the head, leaning on the headboard when made;
/// slept in, the first dented and the second turned and slid down.
fn pillows(shape: &BedShape, resolution: f64) -> Result<Vec<Geometry>, ValidationError> {
    let (half, z0, _) = shape.mattress();
    let top = DECK - 0.01 + MATTRESS + 0.002;
    let count = shape.pillows;
    let across = if count == 2 {
        (half * 2.0 - 0.06) * 0.5
    } else {
        0.6_f64.min(half * 2.0 - 0.04)
    };
    let mut solids = Vec::new();
    for k in 0..count {
        let slept = shape.bedding == "slept-in";
        let dents = if slept && k == 0 {
            vec![Dent {
                at: [0.03, 0.02],
                radius: 0.13,
                depth: 0.05,
            }]
        } else {
            Vec::new()
        };
        let spec = CushionSpec {
            size: [across - 0.02, 0.40],
            corner: 0.03,
            height: 0.14,
            edge: 0.0,
            fullness: 0.45,
            pinch: 0.5,
            dents,
            slump: if slept { 0.0 } else { 0.25 },
            resolution,
            wrinkle: 0.004,
            seed: shape.seed.wrapping_add(u64::from(k) + 7),
            ..CushionSpec::default()
        };
        let (geometry, _) = cushion(&spec)?;
        let x = if count == 2 {
            (f64::from(k) - 0.5) * (across + 0.01)
        } else {
            0.0
        };
        let (slide, yaw) = if slept {
            if k == 1 { (0.14, 0.35) } else { (0.04, -0.05) }
        } else {
            (0.0, 0.0)
        };
        // Lying on the mattress, its crowned bottom sunk a centimetre into the top.
        let pose =
            Pose::at([x, top - 0.012, z0 + 0.22 + slide]).rotated(DQuat::from_rotation_y(yaw));
        solids.push(geometry.placed(pose));
    }
    Ok(solids)
}

impl Family for Bed {
    fn id(&self) -> &str {
        "village:bed"
    }

    fn kind(&self) -> &str {
        "bed"
    }

    fn class(&self) -> &ThingClass {
        &self.class
    }

    fn params(&self) -> &[ParamSpec] {
        BED_PARAMS
    }

    fn states(&self) -> &[StateSpec] {
        BED_STATES
    }

    fn variants(&self) -> u32 {
        1
    }

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        BedShape::of(request, &Params::lenient(request, BED_PARAMS, self.id())).footprint()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the bed is assembled in one reading order"
    )]
    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, BED_PARAMS, self.id())?;
        let shape = BedShape::of(request, &params);
        let class = &self.class;
        let [w, h, l] = shape.footprint();
        // The bedding lasts through level 1, coarsened by the ladder; level 2 draws a box.
        let bedding_size = tiers(class).1;
        let cloth = |element: Element| element.uv(UvMode::Intrinsic).lod_size(bedding_size);
        let (mattress_solid, seam) = mattress(&shape, 0.04)?;
        let mut part = Part::builder("village:bed")
            .element(
                Element::new("bedframe", bed_frame(&shape, 2, true), "furniture")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds)
                    .lod_size(bedding_size),
            )
            .element(
                Element::new("posts", bed_posts(&shape, 2, true), "furniture")
                    .uv(UvMode::Box)
                    .face_slots(FaceSlots::new().top("end_grain"))
                    .lod_size(bedding_size),
            )
            .element(cloth(Element::new("mattress", mattress_solid, "mattress")))
            .element(
                cloth(Element::new("piping", piping(&seam, 6), "mattress"))
                    .lod_size(tiers(class).0),
            );
        let pillow_solids = pillows(&shape, 0.02)?;
        for (k, solid) in pillow_solids.into_iter().enumerate() {
            part = part.element(cloth(Element::new(format!("pillow-{k}"), solid, "pillow")));
        }
        let blanket_slot = if shape.indigo {
            "blanket_indigo"
        } else {
            "blanket_madder"
        };
        if shape.bedding != "stripped" {
            // The draped cloth is level 0's: every second row of a turned-down blanket may
            // pass through itself at the crease, so level 1 draws a slab in its place.
            let sheet = sheet(&shape)?;
            let blanket = blanket(&shape)?;
            part = part
                .element(fine(
                    cloth(Element::new("sheet", sheet.geometry(), "sheet")),
                    class,
                ))
                .element(fine(
                    cloth(Element::new("blanket", blanket.geometry(), blanket_slot)),
                    class,
                ));
            if shape.bedding == "made" {
                let turned = turnover(&shape)?;
                part = part.element(fine(
                    cloth(Element::new("sheet-turn", turned.geometry(), "sheet")),
                    class,
                ));
            }
            let (half, _, z1) = shape.mattress();
            let top = DECK - 0.01 + MATTRESS;
            let from = if shape.bedding == "made" {
                fold_at(&shape)
            } else {
                fold_at(&shape) + 0.3
            };
            part = part.element(super::middle(
                Element::new(
                    "blanket-light",
                    rounded(
                        [-half - 0.06, top - 0.09, from],
                        [half + 0.06, top + 0.012, z1 + 0.03],
                        0.03,
                        2,
                    ),
                    blanket_slot,
                )
                .uv(UvMode::Box),
                class,
            ));
        }
        // Level 2: the frame as boxes and the bedding as one.
        let (half, z0, z1) = shape.mattress();
        let top = DECK - 0.01 + MATTRESS;
        part = part
            .element(coarse(
                Element::new(
                    "frame-stand-in",
                    Geometry::union_all([
                        cube([-w * 0.5, 0.0, 0.0], [w * 0.5, h, POST]),
                        cube([-w * 0.5, 0.0, l - POST], [w * 0.5, shape.foot(), l]),
                        cube([-w * 0.5, RAIL_TOP - 0.16, POST], [w * 0.5, DECK, l - POST]),
                    ]),
                    "furniture",
                )
                .uv(UvMode::Box),
                class,
            ))
            .element(coarse(
                Element::new(
                    "bedding-stand-in",
                    rounded(
                        [-half - 0.03, DECK - 0.01, z0],
                        [half + 0.03, top + 0.03, z1],
                        0.04,
                        1,
                    ),
                    if shape.bedding == "stripped" {
                        "mattress"
                    } else if shape.indigo {
                        "blanket_indigo"
                    } else {
                        "blanket_madder"
                    },
                )
                .uv(UvMode::Box),
                class,
            ));
        part = part.socket(Socket::surface(
            "mattress",
            Pose::at([0.0, top + 0.03, (fold_at(&shape) + z1) * 0.5]),
            SocketSurface::new([half * 1.6, (z1 - fold_at(&shape)) * 0.8])
                .clear(0.4)
                .holding(["book", "cloth"]),
        ));
        Ok(Thing {
            part: part.build()?,
            meta: meta(
                self,
                &["rest", "cloth"],
                [[-w * 0.5, 0.0, 0.0], [w * 0.5, h, l]],
                &["mattress"],
                request,
            ),
        })
    }
}

/// Every drape a bed of `request` makes, for a test to read their reports.
///
/// # Errors
///
/// What the family or the solver refuses.
pub fn bed_drapes(request: &ThingRequest) -> Result<Vec<Draped>, ValidationError> {
    let family = Bed::new();
    let params = Params::of(request, BED_PARAMS, family.id())?;
    let shape = BedShape::of(request, &params);
    if shape.bedding == "stripped" {
        return Ok(Vec::new());
    }
    let sheet = sheet(&shape).map_err(|e| super::refused("sheet", e.to_string()))?;
    let blanket = blanket(&shape).map_err(|e| super::refused("blanket", e.to_string()))?;
    Ok(vec![sheet, blanket])
}

/// The solids a bed of `request` hangs its cloth past, as the solver models them and not
/// grown: the mattress, then the two side rails. A test measures the made cloth against them.
///
/// # Errors
///
/// What the family refuses.
pub fn bed_solids(request: &ThingRequest) -> Result<Vec<Collider>, ValidationError> {
    let family = Bed::new();
    let params = Params::of(request, BED_PARAMS, family.id())?;
    let shape = BedShape::of(request, &params);
    let mut solids = vec![mattress_collider(&shape, 0.0)];
    solids.extend(frame_colliders(&shape, 0.0).into_iter().take(2));
    Ok(solids)
}

/// Half the width of a bed of `request`: its footprint's side, which no cloth passes.
///
/// # Errors
///
/// What the family refuses.
pub fn bed_half_width(request: &ThingRequest) -> Result<f64, ValidationError> {
    let family = Bed::new();
    let params = Params::of(request, BED_PARAMS, family.id())?;
    Ok(BedShape::of(request, &params).width * 0.5)
}

// --- sci-fi ---------------------------------------------------------------------------

/// `scifi:bunk`: a moulded bunk, open or under a pod shell with a privacy curtain, a foam
/// mattress quilted in diamonds, a thermal blanket and a flat pillow.
pub struct Bunk {
    class: ThingClass,
}

impl Bunk {
    /// The family.
    #[must_use]
    pub fn new() -> Self {
        Self {
            class: ThingClass::furniture(),
        }
    }
}

impl Default for Bunk {
    fn default() -> Self {
        Self::new()
    }
}

const BUNK_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "shell",
        range: ParamRange::Choice(&["open", "pod"]),
        doc: "an open frame, or a moulded pod over it",
    },
    ParamSpec {
        name: "drawers",
        range: ParamRange::Int([0, 2]),
        doc: "drawers under the bunk",
    },
];

const BUNK_STATES: &[StateSpec] = &[
    StateSpec {
        name: "bedding",
        values: &["made", "slept-in", "stripped"],
        default: "made",
    },
    StateSpec {
        name: "curtain",
        values: &["open", "drawn"],
        default: "open",
    },
];

/// The bunk's size: two metres long, 0.9 deep, and the pod's height.
const BUNK: [f64; 3] = [2.0, 1.25, 0.9];
/// The bunk's mattress deck.
const BUNK_DECK: f64 = 0.42;

impl Family for Bunk {
    fn id(&self) -> &str {
        "scifi:bunk"
    }

    fn kind(&self) -> &str {
        "bed"
    }

    fn class(&self) -> &ThingClass {
        &self.class
    }

    fn params(&self) -> &[ParamSpec] {
        BUNK_PARAMS
    }

    fn states(&self) -> &[StateSpec] {
        BUNK_STATES
    }

    fn variants(&self) -> u32 {
        1
    }

    fn footprint(&self, _: &ThingRequest) -> [f64; 3] {
        BUNK
    }

    #[allow(
        clippy::too_many_lines,
        reason = "frame, pod, bedding, curtain and levels"
    )]
    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, BUNK_PARAMS, self.id())?;
        let class = &self.class;
        let pod = params.choice("shell") == "pod";
        let drawers = u32::try_from(params.int("drawers")).unwrap_or(0);
        let bedding = request.state.get("bedding").map_or("made", String::as_str);
        let drawn = request.state.get("curtain").is_some_and(|s| s == "drawn");
        let [w, h, d] = BUNK;
        let r = 0.02;
        // The frame is one moulded solid whose pieces overlap and never share a face: a
        // tub the mattress sits in; open, a head end and a shelf on it; under a pod, a
        // shell cut out of one rounded box, open at the front above a lip.
        let well = |base: Geometry| {
            base.subtract(rounded(
                [-w * 0.5 + 0.06, BUNK_DECK - 0.05, 0.04],
                [w * 0.5 - 0.06, BUNK_DECK + 0.1, d - 0.04],
                0.015,
                2,
            ))
        };
        let mut solids = Vec::new();
        if pod {
            let shell = rounded([-w * 0.5, 0.0, 0.0], [w * 0.5, h, d], r, 3)
                .subtract(cube(
                    [-w * 0.5 + 0.06, 0.06, 0.05],
                    [w * 0.5 - 0.06, h - 0.06, d - 0.05],
                ))
                .subtract(rounded(
                    [-w * 0.5 + 0.06, BUNK_DECK - 0.02, d - 0.08],
                    [w * 0.5 - 0.06, h - 0.16, d + 0.05],
                    0.02,
                    2,
                ));
            solids.push(shell);
            solids.push(well(rounded(
                [-w * 0.5 + 0.05, 0.05, 0.04],
                [w * 0.5 - 0.05, BUNK_DECK, d - 0.03],
                r,
                3,
            )));
            solids.push(rounded(
                [w * 0.5 - 0.5, 0.9, 0.04],
                [w * 0.5 - 0.05, 0.94, 0.26],
                0.01,
                2,
            ));
        } else {
            solids.push(well(rounded(
                [-w * 0.5, 0.0, 0.0],
                [w * 0.5 - 0.03, BUNK_DECK, d],
                r,
                3,
            )));
            solids.push(rounded(
                [w * 0.5 - 0.06, 0.0, 0.004],
                [w * 0.5, 0.95, d - 0.004],
                0.015,
                3,
            ));
            solids.push(rounded(
                [w * 0.5 - 0.5, 0.9, 0.01],
                [w * 0.5 - 0.05, 0.94, 0.26],
                0.01,
                2,
            ));
        }
        let mut frame_solid = Geometry::union_all(solids);
        let mut pulls = Vec::new();
        for k in 0..drawers {
            // A drawer front outlined by a 3 mm groove, and its pull.
            let x0 = -w * 0.5 + 0.12 + f64::from(k) * 0.9;
            let front = d;
            let outline = Geometry::union_all([
                cube([x0, 0.08, front - 0.004], [x0 + 0.8, 0.083, front + 0.01]),
                cube([x0, 0.08, front - 0.004], [x0 + 0.003, 0.33, front + 0.01]),
                cube(
                    [x0 + 0.797, 0.08, front - 0.004],
                    [x0 + 0.8, 0.33, front + 0.01],
                ),
                cube([x0, 0.327, front - 0.004], [x0 + 0.8, 0.33, front + 0.01]),
            ]);
            frame_solid = frame_solid.subtract(outline);
            pulls.push(rounded(
                [x0 + 0.3, 0.27, front - 0.001],
                [x0 + 0.5, 0.29, front + 0.0005],
                0.004,
                2,
            ));
        }
        let light = rounded(
            [w * 0.5 - 0.36, 0.875, 0.16],
            [w * 0.5 - 0.14, 0.9, 0.24],
            0.006,
            2,
        );
        let strip = cube(
            [-0.35, BUNK_DECK - 0.07, d - 0.0015],
            [0.35, BUNK_DECK - 0.06, d + 0.0005],
        );
        // The mattress: foam quilted in diamonds.
        let (mx0, mx1) = (-w * 0.5 + 0.045, w * 0.5 - 0.065);
        let (mz0, mz1) = (0.045, d - 0.045);
        let size = [mx1 - mx0, mz1 - mz0];
        let mut tufts = Vec::new();
        for i in 0..18 {
            for j in 0..8 {
                if (i + j) % 2 == 0 {
                    let (x, z) = (
                        -size[0] * 0.5 + 0.05 + f64::from(i) * 0.1,
                        -size[1] * 0.5 + 0.05 + f64::from(j) * 0.1,
                    );
                    if x < size[0] * 0.5 - 0.04 && z < size[1] * 0.5 - 0.04 {
                        tufts.push([x, z]);
                    }
                }
            }
        }
        let (foam, _) = cushion(&CushionSpec {
            size,
            corner: 0.03,
            height: 0.12,
            edge: 0.12 * 0.95,
            fullness: 1.0,
            pinch: 0.0,
            tufts,
            tuft_depth: 0.006,
            resolution: 0.04,
            seed: request.seed,
            ..CushionSpec::default()
        })?;
        let foam = foam.placed(Pose::at([
            (mx0 + mx1) * 0.5,
            BUNK_DECK - 0.055,
            (mz0 + mz1) * 0.5,
        ]));
        let top = BUNK_DECK - 0.055 + 0.12;
        let (pillow, _) = cushion(&CushionSpec {
            size: [0.34, 0.6],
            corner: 0.04,
            height: 0.08,
            edge: 0.03,
            fullness: 0.8,
            pinch: 0.2,
            resolution: 0.025,
            seed: request.seed,
            ..CushionSpec::default()
        })?;
        let pillow = pillow.placed(Pose::at([mx1 - 0.22, top - 0.006, d * 0.5]));
        let bedding_size = tiers(class).1;
        let cloth = |element: Element| element.uv(UvMode::Intrinsic).lod_size(bedding_size);
        let mut part = Part::builder("scifi:bunk")
            // The moulding is level 0's; from level 1 the boxes stand in for it.
            .element(fine(
                Element::new("frame", frame_solid, "case")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
                class,
            ))
            .element(fine(
                Element::new("light", light, "lamp").uv(UvMode::Box),
                class,
            ))
            .element(fine(
                Element::new("status", strip, "status_green").uv(UvMode::Box),
                class,
            ))
            .element(cloth(Element::new("mattress", foam, "foam")))
            .element(cloth(Element::new("pillow", pillow, "foam")));
        if let Some(pulls) = union(pulls) {
            part = part.element(fine(
                Element::new("pulls", pulls, "anodised").uv(UvMode::Box),
                class,
            ));
        }
        let colliders = vec![
            Collider::RoundBox {
                pose: Pose::at([
                    (mx0 + mx1) * 0.5,
                    (BUNK_DECK - 0.055 + top) * 0.5,
                    (mz0 + mz1) * 0.5,
                ]),
                half: [
                    size[0] * 0.5 + 0.003,
                    (top - BUNK_DECK + 0.055) * 0.5 + 0.003,
                    size[1] * 0.5 + 0.003,
                ],
                rounding: 0.03,
            },
            Collider::RoundBox {
                pose: Pose::at([0.0, BUNK_DECK * 0.5, d * 0.5]),
                half: [w * 0.5, BUNK_DECK * 0.5, d * 0.5],
                rounding: r,
            },
            Collider::Plane {
                point: [0.0, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
            },
            Collider::Plane {
                point: [-w * 0.5 + 0.004, 0.0, 0.0],
                normal: [1.0, 0.0, 0.0],
            },
            Collider::Plane {
                point: [0.0, 0.0, d - 0.004],
                normal: [0.0, 0.0, -1.0],
            },
            Collider::Plane {
                point: [0.0, 0.0, 0.004],
                normal: [0.0, 0.0, 1.0],
            },
        ];
        if bedding != "stripped" {
            let slept = bedding == "slept-in";
            // Tucked into the tub: narrower than the bunk, so it falls over the mattress's
            // sides and not over the moulding.
            let blanket_size = [1.45, d - 0.1];
            let spec = ClothSpec {
                size: blanket_size,
                spacing: 0.05,
                start: if slept {
                    Pose::at([mx0 + 0.02, top + 0.1, 0.12]).rotated(DQuat::from_rotation_y(-0.08))
                } else {
                    Pose::at([mx0 + 0.02, top + 0.02, 0.05])
                },
                folds: if slept {
                    vec![Fold {
                        through: [0.9, 0.0],
                        direction: [0.2, 1.0],
                        gap: 0.02,
                    }]
                } else {
                    Vec::new()
                },
                colliders: colliders.clone(),
                thickness: 0.003,
                bend: 8e-3,
                friction: 0.6,
                rumple: Some(Rumple {
                    amplitude: if slept { 0.035 } else { 0.015 },
                    wavelength: 0.2,
                }),
                steps: 240,
                iterations: 16,
                seed: request.seed,
                ..ClothSpec::default()
            };
            let calmer = |amplitude: f64| ClothSpec {
                rumple: (amplitude > 0.0).then_some(Rumple {
                    amplitude,
                    wavelength: 0.2,
                }),
                steps: 320,
                ..spec.clone()
            };
            let blanket = first_drape(
                &Fit::open(),
                vec![
                    spec.clone(),
                    calmer(0.015),
                    calmer(0.0),
                    ClothSpec {
                        folds: Vec::new(),
                        ..calmer(0.01)
                    },
                    ClothSpec {
                        folds: Vec::new(),
                        start: Pose::at([mx0 + 0.02, top + 0.02, 0.05]),
                        ..calmer(0.0)
                    },
                ],
            )?;
            part = part
                .element(fine(
                    cloth(Element::new("blanket", blanket.geometry(), "thermal")),
                    class,
                ))
                .element(super::middle(
                    Element::new(
                        "blanket-light",
                        rounded(
                            [mx0 + 0.02, top - 0.04, 0.03],
                            [mx0 + 1.45, top + 0.01, d - 0.03],
                            0.02,
                            2,
                        ),
                        "thermal",
                    )
                    .uv(UvMode::Box),
                    class,
                ));
        }
        if pod {
            // A curtain on a rail under the lip: gathered into a quarter of the opening when
            // open, along the whole rail when drawn.
            let rail_y = h - 0.17;
            let z = d - 0.03;
            // Drawn, it runs the length of the rail, barely gathered; open, a narrower one is
            // pushed to the head end and hangs in pleats.
            let (rest, from, to) = if drawn {
                (1.9, -w * 0.5 + 0.08, w * 0.5 - 0.08)
            } else {
                (0.85, w * 0.5 - 0.85, w * 0.5 - 0.08)
            };
            // Hung from its near edge: a quarter turn about X takes the rest sheet's `along`
            // straight down and its front out toward +Z.
            let curtain = first_drape(
                &Fit::open(),
                vec![ClothSpec {
                    size: [rest, rail_y - BUNK_DECK - 0.05],
                    spacing: 0.05,
                    start: Pose::at([from, rail_y, z]).rotated(DQuat::from_rotation_x(FRAC_PI_2)),
                    pins: vec![Pin::Edge {
                        edge: ashlar_cloth::Edge::Near,
                        along: [0.0, 1.0],
                        to: [[from, rail_y, z], [to, rail_y, z]],
                    }],
                    colliders: colliders.clone(),
                    thickness: 0.002,
                    bend: 2e-3,
                    friction: 0.5,
                    steps: 200,
                    seed: request.seed,
                    ..ClothSpec::default()
                }],
            )?;
            part = part
                .element(cloth(Element::new(
                    "curtain",
                    curtain.geometry(),
                    "curtain_dark",
                )))
                .element(fine(
                    Element::new(
                        "rail",
                        Geometry::cylinder(0.008, w - 0.12, 12).placed(
                            Pose::at([-w * 0.5 + 0.06, rail_y + 0.01, z])
                                .rotated(DQuat::from_rotation_z(-FRAC_PI_2)),
                        ),
                        "anodised",
                    )
                    .uv(UvMode::Box),
                    class,
                ));
        }
        part = part.element(super::from_middle(
            Element::new(
                "stand-in",
                Geometry::union_all([
                    cube([-w * 0.5, 0.0, 0.0], [w * 0.5 - 0.03, BUNK_DECK - 0.04, d]),
                    cube([w * 0.5 - 0.06, 0.0, 0.0], [w * 0.5, 0.95, d]),
                ]),
                "case",
            )
            .uv(UvMode::Box),
            class,
        ));
        if pod {
            part = part.element(super::from_middle(
                Element::new(
                    "pod-stand-in",
                    cube([-w * 0.5, h - 0.06, 0.0], [w * 0.5, h, d]),
                    "case",
                )
                .uv(UvMode::Box),
                class,
            ));
        }
        part = part.socket(Socket::surface(
            "mattress",
            Pose::at([-0.2, top + 0.03, d * 0.5]),
            SocketSurface::new([1.0, d * 0.6])
                .clear(0.35)
                .holding(["book", "cloth"]),
        ));
        Ok(Thing {
            part: part.build()?,
            meta: meta(
                self,
                &["rest", "cloth"],
                [[-w * 0.5, 0.0, 0.0], [w * 0.5, h, d]],
                &["mattress"],
                request,
            ),
        })
    }
}
