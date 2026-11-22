//! Beds: `village:bed`, an oak bedstead made up with a sheet, a wool blanket and pillows,
//! and `scifi:bunk`, a moulded bunk or sleep pod with a thermal blanket.
//!
//! The bedding is the point of these. The mattress and the pillows are cushions: a crown,
//! a seam, ears pinched at a pillow's corners, button tufts in a mattress, a dent where a
//! head lay. A village bed's sheet and blanket are laid, not solved: placed on the mattress
//! as the solver models it, over its sides and its foot, and stood off it by wrinkles that
//! only ever add (ridges on the top, folds down the hang, a hem that wanders), because the
//! solver hangs a stiff blanket off a bed as a flat plate. A made blanket has the sheet
//! turned down over its head in a soft roll; a slept-in one was thrown back and lies askew
//! in deeper ridges over a rucked sheet. The bunk's slept-in blanket and its curtain are
//! draped by the solver. All of it hangs inside the bed's footprint and out of its mattress
//! and rails, measured on the cloth as made. The frame is joinery: posts worn round at the
//! head, rails, boards sawn to a low arch, a frame-and-panel headboard or turned finials,
//! the post tops in end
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
    Axis, Collision, Element, FaceSlots, Geometry, MirrorPlane, Part, Pose, Socket, SocketSurface,
    UvMode, ValidationError,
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
const RAIL_IN: f64 = 0.06;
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
    let r = 0.012;
    let mut solids = Vec::new();
    let finial = shape.frame == "posted";
    for (x, z, top) in [
        (-w * 0.5, 0.0, head),
        (w * 0.5 - POST, 0.0, head),
        (-w * 0.5, l - POST, foot),
        (w * 0.5 - POST, l - POST, foot),
    ] {
        let top = if finial && detail { top - 0.09 } else { top };
        if finial && detail {
            solids.push(rounded([x, 0.0, z], [x + POST, top, z + POST], r, segments));
        } else {
            solids.push(rounded(
                [x, 0.0, z],
                [x + POST, top - 0.02, z + POST],
                r,
                segments,
            ));
            // The post's head: worn round, as a hand on it for years leaves it.
            solids.push(rounded(
                [x, top - 0.075, z],
                [x + POST, top, z + POST],
                0.03,
                segments,
            ));
        }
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
    let r = 0.01;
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
        } else if detail {
            // One wide board, its top sawn to a low arch and every arris eased.
            parts.push(arched_board(
                [-w * 0.5 + POST - 0.01, w * 0.5 - POST + 0.01],
                [y0, y1],
                (0.045 + (y1 - y0) * 0.06).min(0.09),
                z,
                0.04,
            ));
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

/// A board standing across the bed between `x`, from `y[0]` to a top that rises `rise` from
/// its ends to `y[1]` at its middle, `thick` deep from `z`, its edges filleted.
fn arched_board(x: [f64; 2], y: [f64; 2], rise: f64, z: f64, thick: f64) -> Geometry {
    // Drawn in `[x, -y]` and stood up by a quarter turn about X, which takes the
    // extrusion's depth to +Z.
    let mut profile = vec![[x[0], -y[0]], [x[1], -y[0]]];
    let steps = 14;
    for k in 0..=steps {
        let u = f64::from(k) / f64::from(steps);
        // A flattened arch: most of the rise is taken near the ends, as a sawn bow is.
        let lift = (1.0 - (2.0 * u - 1.0).powi(2)).powf(0.7);
        profile.push([x[1] + (x[0] - x[1]) * u, -(y[1] - rise + rise * lift)]);
    }
    Geometry::extrude(profile, thick)
        .with_cap_bevel(ashlar::CapBevel::fillet(0.008, 2))
        .placed(Pose::at([0.0, 0.0, z]).rotated(DQuat::from_rotation_x(FRAC_PI_2)))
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

/// The two side rails as solids, grown by `grow`: the bedding hangs past them.
fn rail_colliders(shape: &BedShape, grow: f64) -> Vec<Collider> {
    let (w, l) = (shape.width, shape.length);
    [
        -w * 0.5 + RAIL_IN + RAIL * 0.5,
        w * 0.5 - RAIL_IN - RAIL * 0.5,
    ]
    .into_iter()
    .map(|x| Collider::RoundBox {
        pose: Pose::at([x, RAIL_TOP - 0.08, l * 0.5]),
        half: [RAIL * 0.5 + grow, 0.08 + grow, l * 0.5 - POST],
        rounding: 0.006 + grow,
    })
    .collect()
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
            rail_colliders(shape, 0.0)
                .into_iter()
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

/// A smooth step from 0 at `a` to 1 at `b`.
fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One wrinkle on the top of a laid cloth: a low ridge, longer than it is wide.
#[derive(Clone, Copy, Debug)]
struct Ridge {
    /// Its middle, across and along the bed.
    at: [f64; 2],
    /// The way it runs, a unit vector.
    along: [f64; 2],
    /// Half its length and half its width, metres.
    reach: [f64; 2],
    /// How high it stands, metres.
    height: f64,
}

/// How a laid cloth stands off the mattress it lies on: ridges on its top, folds down its
/// hang and a hem that is not level. Every layer of a made bed reads the same field, so a
/// sheet turned down over a blanket lies in the blanket's wrinkles and never through them.
#[derive(Clone, Debug)]
struct Wrinkles {
    ridges: Vec<Ridge>,
    /// The deepest a fold of the hang stands out, metres.
    fold: f64,
    /// Per side, the two waves of the folds: `[wave number, phase]` each.
    waves: [[[f64; 2]; 2]; 2],
    /// Per side, how far a fold leans along the bed for each metre it hangs.
    lean: [f64; 2],
    /// Per side, the hem's two waves along the bed: `[wave number, phase]`.
    hem: [[[f64; 2]; 2]; 2],
    /// Where along the bed the field starts to die away to nothing at the foot, and where
    /// it has.
    foot: [f64; 2],
    /// Where along the bed the ridges start to die away, and where they have.
    until: [f64; 2],
}

/// The surface a made bed's cloth is laid on: the mattress as the solver models it, a box
/// with rounded edges, and every point a given distance off it. A cloth laid by this is
/// placed, not solved: it follows the mattress over its sides and its head and foot, and
/// stands off it by its `lift` and by the wrinkles, which only ever add. The solver hangs a
/// stiff blanket off a bed as a flat plate, and one turned down over itself as a wing past
/// the bed's side; a placed one hangs in folds inside the footprint.
#[derive(Clone, Debug)]
struct Lay {
    /// Half the flat of the mattress's top, across.
    flat: f64,
    /// The height of the middles of the rounds of its top edges.
    y: f64,
    /// Where the flat of its top starts and ends along the bed.
    z: [f64; 2],
    /// The round of its edges.
    round: f64,
    /// The top of the mattress as a solid, to measure a laid cloth against.
    mattress: Collider,
    wrinkles: Wrinkles,
}

/// One row of a laid cloth's grid.
#[derive(Clone, Copy, Debug)]
struct LaidRow {
    /// Where along the bed, by the mattress's own surface.
    along: f64,
    /// How far its front stands off the mattress, before the wrinkles.
    lift: f64,
    /// Its place along the cloth at rest, metres.
    rest: f64,
    /// How much of the hem's wander this row takes, 0 to 1.
    wander: f64,
}

/// What a [`Lay`] is drawn from: the mattress and how its cloth wrinkles.
#[derive(Clone, Copy, Debug)]
struct LaySpec {
    /// Half the mattress's width.
    half: f64,
    /// Its top.
    top: f64,
    /// Its head and foot, along the bed.
    ends: [f64; 2],
    /// The round of its edges.
    round: f64,
    /// Where along the bed the wrinkles of the top start: the head edge of the cloth that
    /// carries them.
    from: f64,
    /// Where the ridges' middles stop, and where along the bed the ridges start to die away
    /// and have: a sheet's are gone before the blanket over it starts.
    to: f64,
    until: [f64; 2],
    /// How many ridges the top carries, their least and greatest height, and their least
    /// and greatest half width.
    ridges: (u32, [f64; 2], [f64; 2]),
    /// The deepest a fold of the hang may stand out.
    room: f64,
    seed: u64,
}

impl Lay {
    /// A village bed's blanket's, and the turn-down's that lies on it. Made, the blanket
    /// starts at the turn-down and is smoothed; slept in, it was thrown back a third of a
    /// metre and lies in deeper ridges.
    fn of(shape: &BedShape) -> Self {
        let (half, z0, z1) = shape.mattress();
        // What stands furthest off the mattress is the sheet turned down over the blanket;
        // the folds get the room between that and the footprint's side.
        let blanket = if shape.quilt { 0.012 } else { 0.008 };
        let room = shape.width * 0.5 - half - (BLANKET_LIFT + blanket + TURN_GAP + TURN) - 0.003;
        let slept = shape.bedding == "slept-in";
        Self::new(&LaySpec {
            half,
            top: DECK - 0.01 + MATTRESS,
            ends: [z0, z1],
            round: 0.04,
            from: blanket_head(shape),
            to: z1 - 0.12,
            until: [f64::MAX * 0.5, f64::MAX],
            ridges: if slept {
                (17, [0.014, 0.034], [0.07, 0.11])
            } else {
                (13, [0.008, 0.017], [0.04, 0.07])
            },
            room: room.clamp(0.0, 0.034),
            seed: shape.seed,
        })
    }

    /// A village bed's under sheet's: smooth when the bed is made, rucked where a sleeper
    /// lay when it was slept in, and smooth again before the blanket starts.
    fn of_sheet(shape: &BedShape) -> Self {
        let (half, z0, z1) = shape.mattress();
        let head = blanket_head(shape);
        let slept = shape.bedding == "slept-in";
        Self::new(&LaySpec {
            half,
            top: DECK - 0.01 + MATTRESS,
            ends: [z0, z1],
            round: 0.04,
            from: z0 + 0.3,
            to: head - 0.12,
            until: [head - 0.2, head - 0.11],
            ridges: if slept {
                (10, [0.006, 0.013], [0.035, 0.055])
            } else {
                (0, [0.0, 0.0], [0.04, 0.04])
            },
            room: 0.0,
            seed: shape.seed.wrapping_add(11),
        })
    }

    fn new(spec: &LaySpec) -> Self {
        let (half, [z0, z1], round, top, fold) =
            (spec.half, spec.ends, spec.round, spec.top, spec.from);
        let mut rng = ashlar_things::SplitMix64::new(spec.seed ^ 0x006c_6179_5f62_6564);
        let flat = half - round;
        let mut ridges = Vec::new();
        // Long low ridges over the top, mostly across the bed, where the blanket was pulled
        // straight; a few shorter ones by its head, where a hand smoothed it last.
        let (count, heights, widths) = spec.ridges;
        for k in 0..count {
            let near_head = k * 3 < count;
            let turn = rng.range(-0.55, 0.55) + if rng.unit() < 0.25 { FRAC_PI_2 } else { 0.0 };
            ridges.push(Ridge {
                at: [
                    rng.range(-flat * 0.9, flat * 0.9),
                    if near_head {
                        rng.range(fold + 0.02, (fold + 0.3).min(spec.to))
                    } else {
                        rng.range((fold + 0.25).min(spec.to - 0.01), spec.to)
                    },
                ],
                along: [turn.cos(), turn.sin()],
                reach: [
                    rng.range(0.22, 0.5) * if near_head { 0.7 } else { 1.0 },
                    rng.range(widths[0], widths[1]),
                ],
                height: rng.range(heights[0], heights[1]),
            });
        }
        let mut wave = |length: [f64; 2]| -> [f64; 2] {
            [
                2.0 * PI / rng.range(length[0], length[1]),
                rng.range(0.0, 2.0 * PI),
            ]
        };
        let waves = [
            [wave([0.27, 0.36]), wave([0.44, 0.62])],
            [wave([0.27, 0.36]), wave([0.44, 0.62])],
        ];
        let hem = [
            [wave([0.7, 1.1]), wave([0.3, 0.45])],
            [wave([0.7, 1.1]), wave([0.3, 0.45])],
        ];
        let lean = [rng.range(-0.35, 0.35), rng.range(-0.35, 0.35)];
        Self {
            flat,
            y: top - round,
            z: [z0 + round, z1 - round],
            round,
            mattress: Collider::RoundBox {
                pose: Pose::at([0.0, top - 0.1, (z0 + z1) * 0.5]),
                half: [half, 0.1, (z1 - z0) * 0.5],
                rounding: round,
            },
            wrinkles: Wrinkles {
                ridges,
                fold: spec.room,
                waves,
                lean,
                hem,
                foot: [z1 - 0.2, z1 - 0.03],
                until: spec.until,
            },
        }
    }

    /// How far past the flat of the top a cloth's rest place `s` is on the mattress's own
    /// surface, how far round the edge it has turned, and how far it hangs below the round.
    /// `radius` is the round the cloth itself takes, the mattress's and its lift.
    fn over(past: f64, radius: f64) -> (f64, f64) {
        let arc = radius * FRAC_PI_2;
        if past <= 0.0 {
            (0.0, 0.0)
        } else if past < arc {
            (past / radius, 0.0)
        } else {
            (FRAC_PI_2, past - arc)
        }
    }

    /// How far the wrinkles stand the cloth off at a place on the mattress's surface:
    /// `across` signed from the middle, `along` from the bed's head, both measured on the
    /// mattress itself.
    fn wrinkle(&self, across: f64, along: f64) -> f64 {
        let w = &self.wrinkles;
        let past = across.abs() - self.flat;
        let arc = self.round * FRAC_PI_2;
        // The ridges are gone before the edge: stood off round it, the cloth would have
        // further to go than it is long.
        let on_top = 1.0 - smooth(-0.13, -0.01, past);
        let hanging = smooth(0.04, arc + 0.13, past);
        let side = usize::from(across > 0.0);
        let leant = along + w.lean[side] * past.max(0.0);
        let [a, b] = w.waves[side];
        let folds = 0.45 * (0.5 + 0.5 * (a[0] * leant + a[1]).sin())
            + 0.55 * (0.5 + 0.5 * (b[0] * leant + b[1]).sin());
        let mut d = w.fold * hanging * folds;
        if on_top > 0.0 {
            // Where two ridges cross the higher one shows, and the cloth is not heaped: a
            // sum would stand it twice as steep there and stretch it.
            let mut heaped = 0.0;
            for ridge in &w.ridges {
                let (x, z) = (across - ridge.at[0], along - ridge.at[1]);
                let u = (x * ridge.along[0] + z * ridge.along[1]) / ridge.reach[0];
                let v = (z * ridge.along[0] - x * ridge.along[1]) / ridge.reach[1];
                heaped += (ridge.height * (-u * u - v * v).exp()).powi(4);
            }
            d += on_top * heaped.sqrt().sqrt() * (1.0 - smooth(w.until[0], w.until[1], along));
        }
        d * (1.0 - smooth(w.foot[0], w.foot[1], along))
    }

    /// How much longer or shorter than its middling length the hang is at `along`, as a
    /// factor, on the side `across` is on.
    fn hem(&self, across: f64, along: f64) -> f64 {
        let [a, b] = self.wrinkles.hem[usize::from(across > 0.0)];
        1.0 + 0.1 * (a[0] * along + a[1]).sin() + 0.07 * (b[0] * along + b[1]).sin()
    }

    /// The point of a cloth whose front stands `lift` off the mattress, at its rest place
    /// `s` across (signed, from the middle) and `along` the bed on the mattress's flat, or
    /// past its head or foot round the edge there.
    fn point(&self, s: f64, along: f64, lift: f64) -> [f64; 3] {
        let radius = self.round + lift;
        let sign = if s < 0.0 { -1.0 } else { 1.0 };
        let (alpha, drop) = Self::over(s.abs() - self.flat, radius);
        let xc = s.clamp(-self.flat, self.flat);
        let (beta, zc) = if along < self.z[0] {
            ((along - self.z[0]) / radius, self.z[0])
        } else if along > self.z[1] {
            ((along - self.z[1]) / radius, self.z[1])
        } else {
            (0.0, along)
        };
        // The same place on the mattress's own surface, where the wrinkles are drawn.
        let across = sign * (xc.abs() + alpha * self.round + drop);
        let d = self.wrinkle(across, zc + beta * self.round * alpha.cos());
        // Only the top goes round the head and the foot: the hang runs straight on past
        // them, beside the rails, so the turn dies away round the side's edge.
        let turned = beta * alpha.cos();
        let n = [
            sign * alpha.sin() * turned.cos(),
            alpha.cos() * turned.cos(),
            turned.sin(),
        ];
        let out = radius + d;
        [
            xc + n[0] * out,
            self.y - drop + n[1] * out,
            zc + n[2] * out + (along - zc) * (1.0 - alpha.cos()),
        ]
    }

    /// A cloth laid on the mattress: `top` columns across the flat of the top, three round
    /// each edge and `hang` metres down each side in `down` columns, the hem wandering by
    /// `Lay::hem`; one row of points for each of `rows`. Its report is measured on the cloth
    /// as laid: how far into the mattress its thickened solid goes, and how far its longest
    /// edge is from its rest length.
    fn cloth(
        &self,
        thickness: f64,
        hang: f64,
        [top, down]: [u32; 2],
        rows: &[LaidRow],
        wander: f64,
    ) -> Draped {
        // The columns by their rest places on the flat, round the edge and down the hang, as
        // fractions the rows' own rounds are put to.
        let mut columns: Vec<(f64, f64, f64)> = Vec::new();
        for k in (1..=down).rev() {
            columns.push((-1.0, 1.0, f64::from(k) / f64::from(down)));
        }
        for k in (1..=3).rev() {
            columns.push((-1.0, f64::from(k) / 3.0, 0.0));
        }
        for k in 0..=top {
            columns.push((2.0 * f64::from(k) / f64::from(top) - 1.0, 0.0, 0.0));
        }
        for k in 1..=3 {
            columns.push((1.0, f64::from(k) / 3.0, 0.0));
        }
        for k in 1..=down {
            columns.push((1.0, 1.0, f64::from(k) / f64::from(down)));
        }
        let mut points = Vec::with_capacity(columns.len() * rows.len());
        let mut uvs = Vec::with_capacity(points.capacity());
        for row in rows {
            let arc = (self.round + row.lift) * FRAC_PI_2;
            for &(flat, round, hung) in &columns {
                let side = flat.signum();
                // The hem wanders by the mattress's own measure along the bed.
                let length = hang * self.hem(side, row.along.clamp(self.z[0], self.z[1]));
                let s = flat * self.flat + side * (round * arc + hung * length);
                // A free edge across the bed wanders too, a centimetre or so.
                let along = row.along
                    + row.wander
                        * wander
                        * ((s * 5.1 + self.wrinkles.waves[0][0][1]).sin() * 0.6
                            + (s * 13.0 + self.wrinkles.waves[1][0][1]).sin() * 0.4);
                points.push(self.point(s, along, row.lift));
                uvs.push([
                    s + self.flat + arc + hang * 1.2,
                    row.rest + along - row.along,
                ]);
            }
        }
        let n = columns.len();
        let mut stretch: f64 = 1.0;
        for r in 0..rows.len() {
            for c in 0..n {
                let i = r * n + c;
                for j in [
                    (c + 1 < n).then_some(i + 1),
                    (r + 1 < rows.len()).then_some(i + n),
                ]
                .into_iter()
                .flatten()
                {
                    let made = DVec3::from_array(points[i]).distance(DVec3::from_array(points[j]));
                    let rest = (uvs[i][0] - uvs[j][0]).hypot(uvs[i][1] - uvs[j][1]);
                    stretch = stretch.max(made / rest.max(1e-9));
                }
            }
        }
        let mattress = &self.mattress;
        let penetration = ashlar::grid::tessellate(
            &points,
            n,
            &uvs,
            &ashlar::GridBack::Thickness(thickness),
            45.0,
        )
        .map_or(f64::INFINITY, |mesh| {
            mesh.positions
                .iter()
                .map(|p| -outside(mattress, *p))
                .fold(0.0, f64::max)
        });
        Draped {
            columns: n,
            rows: rows.len(),
            points,
            uvs,
            thickness,
            report: ashlar_cloth::DrapeReport {
                penetration,
                stretch,
                closest: f64::INFINITY,
                residual: 0.0,
            },
        }
    }
}

/// How far a made blanket's back stands off the mattress: the sheet lies in that room.
const BLANKET_LIFT: f64 = 0.004;
/// The thickness of the sheet's turn-down, doubled linen with its hem.
const TURN: f64 = 0.004;
/// The room between the blanket's face and the turn-down lying on it.
const TURN_GAP: f64 = 0.001;
/// How far a made blanket hangs below the round of the mattress's edge, at its middling.
const HANG: f64 = 0.23;

/// Rows of a laid cloth from `from` to `to` along the bed, about `step` apart, at one lift.
fn laid_rows(from: f64, to: f64, step: f64, lift: f64) -> Vec<LaidRow> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few dozen rows"
    )]
    let count = (((to - from) / step).ceil() as u32).max(1);
    (0..=count)
        .map(|k| {
            let along = from + (to - from) * f64::from(k) / f64::from(count);
            LaidRow {
                along,
                lift,
                rest: along,
                wander: 0.0,
            }
        })
        .collect()
}

/// How many columns a laid cloth takes over the flat of a bed's top.
fn laid_columns(lay: &Lay, step: f64) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few dozen columns"
    )]
    let count = (lay.flat * 2.0 / step).ceil() as u32;
    // A wide bed's columns are wider, not more: the ridges run across them.
    count.clamp(4, 22)
}

/// Where the blanket's head edge lies: at the turn-down on a made bed, a third of a metre
/// further down a slept-in one.
fn blanket_head(shape: &BedShape) -> f64 {
    fold_at(shape)
        + if shape.bedding == "slept-in" {
            0.3
        } else {
            0.0
        }
}

/// The under sheet, where it shows: from round the mattress's head to under the blanket,
/// hanging a hand down each side.
fn sheet(shape: &BedShape) -> Result<Draped, ValidationError> {
    let lay = Lay::of_sheet(shape);
    let lift = SHEET + 0.0008;
    let radius = lay.round + lift;
    let slept = shape.bedding == "slept-in";
    let rows = laid_rows(
        lay.z[0] - radius * 0.8,
        blanket_head(shape) + 0.14,
        if slept { 0.055 } else { 0.08 },
        lift,
    );
    let draped = lay.cloth(SHEET, 0.1, [laid_columns(&lay, 0.055), 2], &rows, 0.0);
    solid(draped, &Fit::sheet(shape)).map_err(|e| super::refused("sheet", e.to_string()))
}

/// The blanket: from its head edge to round the mattress's foot, hanging in folds down each
/// side to a hem that wanders. Slept in, its head edge was thrown back and lies askew.
fn blanket(shape: &BedShape) -> Result<Draped, ValidationError> {
    let lay = Lay::of(shape);
    let thickness = if shape.quilt { 0.012 } else { 0.008 };
    let lift = BLANKET_LIFT + thickness;
    let radius = lay.round + lift;
    let slept = shape.bedding == "slept-in";
    let mut rows = laid_rows(blanket_head(shape), lay.z[1] + radius * 0.8, 0.055, lift);
    if slept {
        for (row, wander) in rows.iter_mut().zip([1.0, 0.7, 0.35]) {
            row.wander = wander;
        }
    }
    let draped = lay.cloth(
        thickness,
        HANG,
        [laid_columns(&lay, 0.055), 5],
        &rows,
        if slept { 0.08 } else { 0.0 },
    );
    solid(draped, &Fit::blanket(shape)).map_err(|e| super::refused("blanket", e.to_string()))
}

/// The sheet turned down over a made blanket's head: it comes round the blanket's edge in
/// a soft roll and lies on the blanket, in the blanket's own wrinkles, to a hem that wanders
/// a little. The turn state sets how deep.
fn laid_turnover(shape: &BedShape) -> Result<Draped, ValidationError> {
    let lay = Lay::of(shape);
    let blanket = if shape.quilt { 0.012 } else { 0.008 };
    let fold = fold_at(shape);
    let depth = shape.turn - 0.12;
    let upper = BLANKET_LIFT + blanket + TURN_GAP + TURN;
    let lower = SHEET + 0.0015;
    let roll = (upper - lower) * 0.5;
    let middle = (upper + lower) * 0.5;
    let crease = fold - 0.001;
    let mut rows = Vec::new();
    // Round the blanket's edge, from just short of underneath to the top.
    let turns = [0.85, 0.68, 0.5, 0.3, 0.12];
    for part in turns {
        let angle = PI * part;
        rows.push(LaidRow {
            along: crease - roll * angle.sin(),
            lift: middle + roll * angle.cos(),
            rest: crease - roll * angle,
            wander: 0.0,
        });
    }
    let lying = laid_rows(crease, fold + depth, 0.065, upper);
    let last = lying.len() - 1;
    for (k, row) in lying.into_iter().enumerate() {
        rows.push(LaidRow {
            wander: match last - k {
                0 => 1.0,
                1 => 0.5,
                _ => 0.0,
            },
            ..row
        });
    }
    let draped = lay.cloth(
        TURN,
        HANG - 0.07,
        [laid_columns(&lay, 0.055), 5],
        &rows,
        0.012,
    );
    solid(
        draped,
        &Fit {
            solids: Vec::new(),
            ..Fit::sheet(shape)
        },
    )
    .map_err(|e| super::refused("laid-turnover", e.to_string()))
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
        // Under a sheet the mattress shows only its sides, so its tufts and crown are drawn
        // finely on a stripped bed alone.
        let (mattress_solid, seam) = mattress(
            &shape,
            if shape.bedding == "stripped" {
                0.04
            } else {
                0.09
            },
        )?;
        let mut part = Part::builder("village:bed")
            .element(
                Element::new("bedframe", bed_frame(&shape, 2, true), "furniture")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds)
                    .lod_size(bedding_size),
            )
            .element(
                // A post is a length of oak stood on end: its grain runs up it.
                Element::new("posts", bed_posts(&shape, 2, true), "furniture")
                    .uv(UvMode::Box)
                    .uv_transform(ashlar::UvTransform::IDENTITY.rotated(90.0))
                    .face_slots(FaceSlots::new().top("end_grain"))
                    .lod_size(bedding_size),
            )
            .element(cloth(Element::new("mattress", mattress_solid, "mattress")))
            .element(
                cloth(Element::new("piping", piping(&seam, 6), "mattress"))
                    .lod_size(tiers(class).0),
            );
        let pillow_solids = pillows(&shape, 0.025)?;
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
                let turned = laid_turnover(&shape)?;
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
    solids.extend(rail_colliders(&shape, 0.0));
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
/// mattress quilted in diamonds, a blanket and a pillow in a cotton case.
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
    // Which end the pillow, the head shelf and the lamp are at, seen from
    // the side you get in: a bunk against a wall has its head where the
    // room wants it, and a turn alone cannot move it to the other end.
    StateSpec {
        name: "head",
        values: &["right", "left"],
        default: "right",
    },
];

/// The thickness of a bunk's thermal blanket.
const THERMAL: f64 = 0.004;

/// The bunk's size: 2.05 m long, 0.9 deep, and the open frame's height to its
/// curtain rail.
const BUNK: [f64; 3] = [2.05, 1.95, 0.9];
/// The pod's height.
const POD_HEIGHT: f64 = 1.25;
/// The open frame's tube radius.
const TUBE: f64 = 0.02;
/// The open frame's curtain rail, above the deck's floor.
const CURTAIN_RAIL: f64 = 1.88;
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

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let pod = Params::of(request, BUNK_PARAMS, self.id())
            .is_ok_and(|params| params.choice("shell") == "pod");
        if pod {
            [BUNK[0], POD_HEIGHT, BUNK[2]]
        } else {
            BUNK
        }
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
        let [w, h, d] = self.footprint(request);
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
        let mut part_extras: Option<(Geometry, Option<Geometry>)> = None;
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
            // Open: the deck the mattress lies on and a padded headboard,
            // inside a frame of tube drawn below.
            solids.push(cube(
                [-w * 0.5 + 0.04, BUNK_DECK - 0.075, 0.04],
                [w * 0.5 - 0.04, BUNK_DECK - 0.055, d - 0.04],
            ));
            solids.push(rounded(
                [w * 0.5 - 0.062, BUNK_DECK - 0.06, 0.05],
                [w * 0.5 - 0.036, 0.98, d - 0.05],
                0.012,
                2,
            ));
        }
        let mut frame_solid = Geometry::union_all(solids);
        let mut pulls = Vec::new();
        if !pod {
            let (tubes, boxes) = open_frame(w, h, d, drawers, &mut pulls);
            part_extras = Some((tubes, boxes));
        }
        for k in (0..drawers).filter(|_| pod) {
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
        // A plump pillow in a cotton case, its ears pinched and its seam
        // wrinkled; slept in, dented where a head lay.
        let dents = if bedding == "slept-in" {
            vec![Dent {
                at: [0.0, 0.03],
                radius: 0.12,
                depth: 0.045,
            }]
        } else {
            Vec::new()
        };
        let (pillow, _) = cushion(&CushionSpec {
            size: [0.36, 0.6],
            corner: 0.03,
            height: 0.13,
            edge: 0.0,
            fullness: 0.45,
            pinch: 0.5,
            dents,
            resolution: 0.02,
            wrinkle: 0.004,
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
            .element(cloth(Element::new("pillow", pillow, "pillow")));
        if let Some(pulls) = union(pulls) {
            part = part.element(fine(
                Element::new("pulls", pulls, "anodised").uv(UvMode::Box),
                class,
            ));
        }
        if let Some((tubes, boxes)) = part_extras {
            part = part
                .element(fine(
                    Element::new("tubes", tubes, "anodised")
                        .uv(UvMode::Box)
                        .collision(Collision::Bounds),
                    class,
                ))
                .element(fine(
                    Element::new(
                        "shelf",
                        rounded(
                            [w * 0.5 - 0.27, 1.0, 0.05],
                            [w * 0.5 - 0.05, 1.025, d - 0.05],
                            0.006,
                            2,
                        ),
                        "case",
                    )
                    .uv(UvMode::Box),
                    class,
                ))
                .socket(Socket::surface(
                    "top",
                    Pose::at([w * 0.5 - 0.16, 1.025, d * 0.5]),
                    SocketSurface::new([0.18, d - 0.16]).clear(0.3),
                ));
            if let Some(boxes) = boxes {
                part = part.element(fine(
                    Element::new("drawers", boxes, "case").uv(UvMode::Box),
                    class,
                ));
            }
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
            let blanket = if slept {
                // The mattress stands 4 cm in from the bunk's sides, and a 5 cm
                // cloth caught in that channel tears itself apart: the blanket
                // falls on the mattress as if it filled the bunk side to side.
                let mut colliders = colliders.clone();
                colliders[0] = Collider::RoundBox {
                    pose: Pose::at([(mx0 + mx1) * 0.5, (BUNK_DECK - 0.055 + top) * 0.5, d * 0.5]),
                    half: [
                        size[0] * 0.5 + 0.003,
                        (top - BUNK_DECK + 0.055) * 0.5 + 0.003,
                        d * 0.5 - 0.004,
                    ],
                    rounding: 0.03,
                };
                // Kicked off in the night, it lies over the hollows and the ridges
                // of where someone lay: two soft lumps under it that are not drawn.
                let lumps = [
                    ([mx0 + 0.6, top + 0.03, d * 0.6], [0.32, 0.045, 0.13]),
                    ([mx0 + 1.1, top + 0.02, d * 0.32], [0.16, 0.035, 0.1]),
                ]
                .map(|(at, half)| Collider::RoundBox {
                    pose: Pose::at(at),
                    half,
                    rounding: 0.03,
                });
                colliders.extend(lumps);
                let spec = ClothSpec {
                    size: blanket_size,
                    spacing: 0.035,
                    start: Pose::at([mx0 + 0.02, top + 0.1, 0.05]),
                    // Thrown back square across the bunk: a fold slanted across
                    // the grid tore the drape at its crease for every seed.
                    folds: vec![Fold {
                        through: [0.9, 0.0],
                        direction: [0.0, 1.0],
                        gap: 0.02,
                    }],
                    colliders,
                    thickness: 0.003,
                    bend: 8e-3,
                    friction: 0.6,
                    rumple: Some(Rumple {
                        amplitude: 0.05,
                        wavelength: 0.25,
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
                first_drape(
                    &Fit::open(),
                    vec![
                        spec.clone(),
                        calmer(0.03),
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
                )?
                .geometry()
            } else {
                // Made, it is laid as the village bed's is: placed on the mattress in its own
                // creases, a thin foil-backed sheet that keeps every one, its edges over the
                // mattress's sides to the tub's rim. The lay runs head to foot along its own
                // Z, so it is turned a quarter to lie along the bunk.
                let lay = Lay::new(&LaySpec {
                    half: size[1] * 0.5,
                    top,
                    ends: [0.0, size[0]],
                    round: 0.03,
                    from: size[0] - 0.02 - blanket_size[0],
                    to: size[0] - 0.12,
                    until: [f64::MAX * 0.5, f64::MAX],
                    ridges: (16, [0.006, 0.013], [0.022, 0.04]),
                    room: 0.007,
                    seed: request.seed,
                });
                let lift = 0.002 + THERMAL;
                let mut rows = laid_rows(
                    size[0] - 0.02 - blanket_size[0],
                    lay.z[1] + (lay.round + lift) * 0.8,
                    0.04,
                    lift,
                );
                // Its head edge wanders: it was thrown back, not cut to a line.
                rows[0].wander = 1.0;
                rows[1].wander = 0.5;
                let laid = lay.cloth(THERMAL, 0.028, [laid_columns(&lay, 0.04), 2], &rows, 0.012);
                solid(laid, &Fit::open())?.geometry().placed(
                    Pose::at([mx1, 0.0, (mz0 + mz1) * 0.5])
                        .rotated(DQuat::from_rotation_y(-FRAC_PI_2)),
                )
            };
            part = part
                .element(fine(
                    cloth(Element::new("blanket", blanket, "thermal")),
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
        if !pod {
            part = part.element(cloth(Element::new(
                "curtain",
                open_curtain(w, d, drawn, request.seed)?.geometry(),
                "curtain_dark",
            )));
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
                    cube(
                        [w * 0.5 - 0.06, 0.0, 0.0],
                        [w * 0.5, if pod { 0.95 } else { h }, d],
                    ),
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
        let mut part = part.build()?;
        if request.state.get("head").is_some_and(|s| s == "left") {
            head_left(&mut part);
        }
        Ok(Thing {
            part,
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

/// The bunk made with its head at `-X`, on the left of someone facing it:
/// every element mirrored through `X = 0` and every socket with it. Its
/// footprint is symmetric about the plane, so nothing else moves.
fn head_left(part: &mut Part) {
    let plane = MirrorPlane::new(Axis::X, 0.0);
    for element in &mut part.elements {
        element.geometry = element.geometry.clone().mirrored(plane);
    }
    for socket in &mut part.sockets {
        socket.pose.translation.x = -socket.pose.translation.x;
    }
}

/// A tube from `a` to `b`, `TUBE` in radius.
fn tube(a: [f64; 3], b: [f64; 3]) -> Geometry {
    let (a, b) = (DVec3::from_array(a), DVec3::from_array(b));
    let along = b - a;
    Geometry::cylinder(TUBE, along.length(), 12).placed(
        Pose::at(a.to_array()).rotated(DQuat::from_rotation_arc(DVec3::Y, along.normalize())),
    )
}

/// The open bunk's frame of tube, `w` long, `h` high to its posts' tops and
/// `d` deep: four posts, rails under the deck and along its sides, the head's
/// cross rails and the curtain rail along the front; and, when `drawers` is
/// more than none, the drawer boxes under the deck with their pulls in
/// `pulls`.
fn open_frame(
    w: f64,
    h: f64,
    d: f64,
    drawers: u32,
    pulls: &mut Vec<Geometry>,
) -> (Geometry, Option<Geometry>) {
    let (x0, x1) = (-w * 0.5 + TUBE, w * 0.5 - TUBE);
    let (z0, z1) = (TUBE, d - 0.035);
    let mut tubes = Vec::new();
    for x in [x0, x1] {
        for z in [z0, z1] {
            tubes.push(tube([x, 0.0, z], [x, h, z]));
        }
        for y in [0.3, BUNK_DECK + 0.09] {
            tubes.push(tube([x, y, z0], [x, y, z1]));
        }
    }
    for y in [0.65, 0.98] {
        tubes.push(tube([x1, y, z0], [x1, y, z1]));
    }
    for z in [z0, z1] {
        tubes.push(tube([x0, 0.3, z], [x1, 0.3, z]));
    }
    tubes.push(tube([x0, CURTAIN_RAIL, z1], [x1, CURTAIN_RAIL, z1]));
    tubes.push(tube([x0, CURTAIN_RAIL, z0], [x0, CURTAIN_RAIL, z1]));
    tubes.push(tube([x1, CURTAIN_RAIL, z0], [x1, CURTAIN_RAIL, z1]));
    let mut boxes = Vec::new();
    for k in 0..drawers.min(2) {
        let a = -w * 0.5 + 0.08 + f64::from(k) * 0.9;
        let front = d - 0.06;
        let body = cube([a, 0.03, 0.08], [a + 0.84, 0.28, front]).subtract(Geometry::union_all([
            cube(
                [a + 0.03, 0.06, front - 0.004],
                [a + 0.81, 0.063, front + 0.01],
            ),
            cube(
                [a + 0.03, 0.247, front - 0.004],
                [a + 0.81, 0.25, front + 0.01],
            ),
        ]));
        boxes.push(body);
        pulls.push(rounded(
            [a + 0.32, 0.2, front - 0.002],
            [a + 0.52, 0.218, front + 0.012],
            0.004,
            2,
        ));
    }
    (Geometry::union_all(tubes), union(boxes))
}

/// The open bunk's privacy curtain on its rail along the front, drawn back to
/// the head end, or drawn across the bunk.
fn open_curtain(w: f64, d: f64, drawn: bool, seed: u64) -> Result<Draped, ValidationError> {
    let key = format!("scifi:bunk|curtain|{drawn}|{}", seed % 4);
    super::shapes::memo(&key, || {
        let (from, to) = if drawn {
            (-w * 0.5 + 0.06, w * 0.5 - 0.06)
        } else {
            (w * 0.5 - 0.62, w * 0.5 - 0.06)
        };
        // Pleated, the curtain stands about 2.5 cm either side of its rod;
        // drawn across, it hangs flat.
        let z = d - 0.03;
        let gather = if drawn { 1.0 } else { 0.92 };
        let spec = ashlar_cloth::HangSpec {
            size: [
                (to - from) / gather,
                CURTAIN_RAIL - 0.02 - (BUNK_DECK + 0.12),
            ],
            spacing: 0.045,
            thickness: 0.003,
            weight: ashlar_cloth::Weight::Linen,
            hold: ashlar_cloth::Hold::Rod {
                from: [from, CURTAIN_RAIL - 0.02, z],
                to: [to, CURTAIN_RAIL - 0.02, z],
                gather,
            },
            behind: Some([[0.0, 0.0, d - 0.055], [0.0, 0.0, 1.0]]),
            colliders: vec![Collider::Plane {
                point: [0.0, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
            }],
            rumple: None,
            seed: seed % 4,
        };
        ashlar_cloth::hang(&spec)
    })
}
