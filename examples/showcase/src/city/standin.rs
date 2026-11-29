//! A far stand-in for each building of the dark city: one part, placed once at
//! the middle of the building, that the coarsest level draws in place of its
//! storeys, ceilings, roofs, roof vents, crown and topper.
//!
//! At that level a tower of forty storeys is otherwise three hundred pieces,
//! seven a storey, because every storey is its own placement wearing its own
//! materials. The stand-in is the same tower as a handful of faces: each
//! tier's four straight runs wear the far facade of its family
//! ([`far::look`]), which draws the windows, the slab edges and the reveals
//! and lights the windows the storeys light ([`far::LIGHTS`]); everything else
//! that is not lit (the corners, the parapets, the roofs, the crown's and the
//! topper's masses, the lobby's portal) wears the same far facade read at one
//! point of plain wall. What glows wears what glows nearer: the lit lines and
//! bands in the tower's neon, the shopfront, a topper's lamps and screen. A
//! topper's steel wears the far facade too, read at the steel swatch it keeps
//! in one window of its repeat, so it stays light without a slot of its own.
//! So a tower is one piece for each family of its tiers, one for its neon, one
//! for its shop, and one for a topper that lights up.
//!
//! The faces stand two centimetres inside the facade, so across the
//! hand-over, where a renderer draws the storeys and the stand-in together,
//! the storeys hide them. Flat faces in the open bake lighter than a facade
//! of reveals and fins, so they carry an occlusion factor; the far facade's
//! own occlusion map does the rest.
use ashlar::{
    Element, Geometry, Instance, Occlusion, Part, Pose, StandIn, UvTransform, ValidationError,
    glam::DVec3,
};

use super::STOREY;
use super::far::{self, BAY_UV, Look};
use super::metropolis::Topper;
use super::storey::{CORNER_LINE, Crown, PARAPET, Plan, ROOF_THICKNESS, Shopfront, far_crown};

/// The feature size past which a stand-in is drawn: between the default
/// ladder's level 1 (35 cm) and level 2 (1.5 m), so it draws level 2 alone.
pub(super) const FROM: f64 = 1.0;

/// How far the faces stand inside the facade.
const INSET: f64 = 0.02;
/// How far the lobby's shop and portal stand in front of it.
const PROUD: f64 = 0.01;

/// What the occlusion rays find on a face of the far facade is multiplied by
/// this. The storeys it stands for are reveals, fins and slab edges that
/// shade one another; the faces are flat in the open. Measured on the cooked
/// city tower against level 1, area-weighted; a test in `tests/city.rs` holds
/// the two levels together.
const FACE_SHADE: Occlusion = Occlusion {
    ambient: 0.53,
    sky: 0.30,
};

/// The same for the shopfront, which stands deep under the lobby's canopy.
const SHOP_SHADE: Occlusion = Occlusion {
    ambient: 0.6,
    sky: 0.05,
};

/// One flat face: four corners anticlockwise seen from the side it faces.
pub(super) type Quad = [[f64; 3]; 4];

/// `quad` with its corners in the order that turns it towards `outward`.
pub(super) fn facing(quad: Quad, outward: DVec3) -> Quad {
    let c = quad.map(DVec3::from_array);
    if (c[2] - c[0]).cross(c[3] - c[1]).dot(outward) >= 0.0 {
        quad
    } else {
        [quad[3], quad[2], quad[1], quad[0]]
    }
}

/// `points` (X/Z) moved `by` along both axes.
pub(super) fn shifted(points: &[[f64; 2]], by: f64) -> Vec<[f64; 2]> {
    points.iter().map(|[x, z]| [x + by, z + by]).collect()
}

/// The middle of `points` (X/Z).
fn centroid(points: &[[f64; 2]]) -> [f64; 2] {
    #[expect(clippy::cast_precision_loss, reason = "a handful of points")]
    let n = points.len().max(1) as f64;
    let sum = points
        .iter()
        .fold([0.0, 0.0], |acc, p| [acc[0] + p[0], acc[1] + p[1]]);
    [sum[0] / n, sum[1] / n]
}

/// The sides of a frustum over the convex outline `low` at `y[0]` and `high`,
/// the same outline grown or shrunk, at `y[1]`, facing out.
pub(super) fn frustum(low: &[[f64; 2]], high: &[[f64; 2]], y: [f64; 2]) -> Vec<Quad> {
    let centre = centroid(low);
    (0..low.len())
        .map(|i| {
            let j = (i + 1) % low.len();
            let quad = [
                [low[i][0], y[0], low[i][1]],
                [low[j][0], y[0], low[j][1]],
                [high[j][0], y[1], high[j][1]],
                [high[i][0], y[1], high[i][1]],
            ];
            let mid = [
                f64::midpoint(low[i][0], low[j][0]) - centre[0],
                f64::midpoint(low[i][1], low[j][1]) - centre[1],
            ];
            facing(quad, DVec3::new(mid[0], 0.0, mid[1]))
        })
        .collect()
}

/// The sides of a prism over the convex outline `ring` from `y[0]` to `y[1]`.
pub(super) fn walls(ring: &[[f64; 2]], y: [f64; 2]) -> Vec<Quad> {
    frustum(ring, ring, y)
}

/// A lit band round `ring` (X/Z) from `y[0]` to `y[1]` as four faces on the
/// sides of its bounding rectangle: a chamfered corner's short face is
/// bridged by the two runs meeting in the air beyond it, which is a sharp
/// corner where the near level's band turns two chamfers, and half the faces.
pub(super) fn band(ring: &[[f64; 2]], y: [f64; 2]) -> Vec<Quad> {
    walls(&rectangle(ring), y)
}

/// The bounding rectangle of `ring` (X/Z), anticlockwise from its low corner.
fn rectangle(ring: &[[f64; 2]]) -> [[f64; 2]; 4] {
    let low = ring.iter().fold([f64::INFINITY; 2], |acc, p| {
        [acc[0].min(p[0]), acc[1].min(p[1])]
    });
    let high = ring.iter().fold([f64::NEG_INFINITY; 2], |acc, p| {
        [acc[0].max(p[0]), acc[1].max(p[1])]
    });
    [low, [high[0], low[1]], high, [low[0], high[1]]]
}

/// The underside of a lit band that stands out from `inner` to `outer` (X/Z)
/// at `y`, facing down: four faces between the two outlines' bounding
/// rectangles, what a viewer below sees of a deep box of light.
pub(super) fn underside(outer: &[[f64; 2]], inner: &[[f64; 2]], y: f64) -> Vec<Quad> {
    let (outer, inner) = (rectangle(outer), rectangle(inner));
    (0..4)
        .map(|i| {
            let j = (i + 1) % 4;
            facing(
                [
                    [outer[i][0], y, outer[i][1]],
                    [outer[j][0], y, outer[j][1]],
                    [inner[j][0], y, inner[j][1]],
                    [inner[i][0], y, inner[i][1]],
                ],
                DVec3::NEG_Y,
            )
        })
        .collect()
}

/// A flat lid over the convex outline `ring` at `y`, facing up: a fan of
/// quads, so `ring` has an even number of points.
pub(super) fn lid(ring: &[[f64; 2]], y: f64) -> Vec<Quad> {
    let at = |i: usize| [ring[i][0], y, ring[i][1]];
    (1..ring.len().saturating_sub(2))
        .step_by(2)
        .map(|i| facing([at(0), at(i), at(i + 1), at(i + 2)], DVec3::Y))
        .collect()
}

/// A regular `sides`-gon of `radius` about `centre` (X/Z).
fn polygon(centre: [f64; 2], radius: f64, sides: u32) -> Vec<[f64; 2]> {
    (0..sides)
        .map(|i| {
            let angle = std::f64::consts::TAU * f64::from(i) / f64::from(sides);
            [
                centre[0] + radius * angle.cos(),
                centre[1] + radius * angle.sin(),
            ]
        })
        .collect()
}

/// A box from `low` to `high` as its four sides and its top.
fn block(low: [f64; 3], high: [f64; 3]) -> Vec<Quad> {
    let ring = [
        [low[0], low[2]],
        [high[0], low[2]],
        [high[0], high[2]],
        [low[0], high[2]],
    ];
    let mut quads = walls(&ring, [low[1], high[1]]);
    quads.extend(lid(&ring, high[1]));
    quads
}

/// Flat faces a far stand-in draws, by what they wear.
#[derive(Default)]
pub(super) struct FarShapes {
    /// Masses, in the far facade read at a point of wall.
    pub solid: Vec<Quad>,
    /// Steel, in the far facade read at its steel swatch.
    pub steel: Vec<Quad>,
    /// Lit edges, in the tower's neon.
    pub crown: Vec<Quad>,
    /// Lamps and beacons.
    pub light: Vec<Quad>,
    /// A billboard's screen.
    pub holo: Vec<Quad>,
}

impl FarShapes {
    /// Every face moved by `by`.
    fn moved(self, by: [f64; 3]) -> Self {
        let move_all = |quads: Vec<Quad>| -> Vec<Quad> {
            quads
                .into_iter()
                .map(|quad| quad.map(|[x, y, z]| [x + by[0], y + by[1], z + by[2]]))
                .collect()
        };
        Self {
            solid: move_all(self.solid),
            steel: move_all(self.steel),
            crown: move_all(self.crown),
            light: move_all(self.light),
            holo: move_all(self.holo),
        }
    }

    fn extend(&mut self, other: Self) {
        self.solid.extend(other.solid);
        self.steel.extend(other.steel);
        self.crown.extend(other.crown);
        self.light.extend(other.light);
        self.holo.extend(other.holo);
    }
}

/// A topper as the far level draws it, in its part's frame: its steel, its
/// dark painted metal and its lights. The lattice of a mast, an antenna's whips, a helipad's
/// markings and rails are under a pixel this far off and are left out.
#[expect(
    clippy::too_many_lines,
    reason = "one arm a topper, each a handful of faces"
)]
pub(super) fn far_topper(topper: Topper) -> FarShapes {
    let mut far = FarShapes::default();
    let beacon = |y: f64, half: f64| block([-half, y - half, -half], [half, y + half, half]);
    match topper {
        Topper::Spire => {
            let profile = [
                (2.6, 0.0),
                (2.6, 1.6),
                (1.6, 2.4),
                (1.1, 8.0),
                (0.6, 16.0),
                (0.12, 26.0),
            ];
            for pair in profile.windows(2) {
                far.steel.extend(frustum(
                    &polygon([0.0, 0.0], pair[0].0, 6),
                    &polygon([0.0, 0.0], pair[1].0, 6),
                    [pair[0].1, pair[1].1],
                ));
            }
            for (radius, y) in [(1.25, 6.0), (0.95, 11.0), (0.62, 16.0)] {
                far.light
                    .extend(walls(&polygon([0.0, 0.0], radius, 6), [y, y + 0.18]));
            }
            far.light.extend(beacon(26.6, 0.22));
        }
        Topper::Mast => {
            for [x, z] in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
                let outward = DVec3::new(x, 0.0, z);
                let across = DVec3::new(-z, 0.0, x).normalize() * 0.12;
                let foot = DVec3::new(x * 0.85, 0.0, z * 0.85);
                let head = DVec3::new(x * 0.15, 14.0, z * 0.15);
                far.steel.push(facing(
                    [foot - across, foot + across, head + across, head - across]
                        .map(|corner| corner.to_array()),
                    outward,
                ));
            }
            far.light.extend(beacon(19.0, 0.16));
        }
        Topper::Helipad => {
            let deck = polygon([0.0, 0.0], 7.0, 8);
            far.steel.extend(walls(&deck, [1.6, 1.9]));
            far.steel.extend(lid(&deck, 1.9));
            for [x, z] in polygon([0.0, 0.0], 7.0 * 0.9 - 0.15, 8) {
                far.light.extend(lid(
                    &[
                        [x - 0.15, z - 0.15],
                        [x + 0.15, z - 0.15],
                        [x + 0.15, z + 0.15],
                        [x - 0.15, z + 0.15],
                    ],
                    1.92,
                ));
            }
        }
        // Plant and an antenna farm's base are dark painted metal: wall.
        Topper::Plant => far.solid.extend(roof_plant(0.0)),
        Topper::Dish => {
            far.steel.extend(frustum(
                &polygon([0.0, 0.0], 0.8, 6),
                &polygon([0.0, 0.0], 0.3, 6),
                [0.0, 2.0],
            ));
            // The dish turned up and away from -Z, both faces.
            let (sin, cos) = 0.8_f64.sin_cos();
            let disc: Vec<[f64; 3]> = polygon([0.0, 0.0], 2.0, 8)
                .into_iter()
                .map(|[x, z]| [x, 3.4 - z * sin, -0.6 + z * cos])
                .collect();
            for i in [1, 3, 5] {
                let quad = [disc[0], disc[i], disc[i + 1], disc[i + 2]];
                far.steel.push(quad);
                far.steel.push([quad[3], quad[2], quad[1], quad[0]]);
            }
        }
        Topper::Antennas => far.solid.extend(block([-1.7, 0.0, -1.5], [1.7, 0.3, 1.5])),
        Topper::Billboard => {
            far.holo.push(facing(
                [
                    [-6.0, 2.0, 0.28],
                    [6.0, 2.0, 0.28],
                    [6.0, 7.0, 0.28],
                    [-6.0, 7.0, 0.28],
                ],
                DVec3::NEG_Z,
            ));
            far.steel.push(facing(
                [
                    [-6.2, 1.8, 0.6],
                    [6.2, 1.8, 0.6],
                    [6.2, 7.2, 0.6],
                    [-6.2, 7.2, 0.6],
                ],
                DVec3::Z,
            ));
            for x in [-5.0, 0.0, 5.0] {
                far.steel.push(facing(
                    [
                        [x - 0.15, 0.0, 0.6],
                        [x + 0.15, 0.0, 0.6],
                        [x + 0.15, 1.8, 0.6],
                        [x - 0.15, 1.8, 0.6],
                    ],
                    DVec3::NEG_Z,
                ));
            }
        }
        Topper::Tank => far.steel.extend(water_tank([0.0, 0.0])),
    }
    far
}

/// Rooftop plant as the far level draws it: the air handler and the tank.
fn roof_plant(x: f64) -> Vec<Quad> {
    let mut quads = block([x - 3.2, 0.0, -1.1], [x + 2.0, 1.6, 1.1]);
    let tank = polygon([x + 3.1, 0.0], 0.9, 4);
    quads.extend(walls(&tank, [0.0, 2.6]));
    quads.extend(lid(&tank, 2.6));
    quads
}

/// A water tank on its legs as the far level draws it, centred on `at`.
fn water_tank(at: [f64; 2]) -> Vec<Quad> {
    let body = polygon(at, 1.8, 6);
    let mut quads = walls(&body, [2.4, 5.4]);
    quads.extend(frustum(&body, &polygon(at, 0.4, 6), [5.4, 6.5]));
    for index in 0..4 {
        let angle = f64::from(index) * std::f64::consts::FRAC_PI_2 + std::f64::consts::FRAC_PI_4;
        let (sin, cos) = angle.sin_cos();
        let foot = DVec3::new(at[0] + 1.3 * cos, 0.0, at[1] + 1.3 * sin);
        let across = DVec3::new(-sin, 0.0, cos) * 0.1;
        quads.push(facing(
            [
                foot - across,
                foot + across,
                foot + across + DVec3::Y * 2.4,
                foot - across + DVec3::Y * 2.4,
            ]
            .map(|corner| corner.to_array()),
            DVec3::new(cos, 0.0, sin),
        ));
    }
    quads
}

/// What stands on a tenement's roof beside its tank: a stair head or plant,
/// at `x` along it.
#[derive(Clone, Copy, Debug)]
pub(super) enum Service {
    Access(f64),
    Plant(f64),
}

/// One level of a building's stack, as the stand-in reads it.
#[derive(Clone, Debug)]
pub(super) struct Level {
    pub plan: &'static Plan,
    /// Its base over the building's base.
    pub y: f64,
    pub height: f64,
    pub kind: Kind,
}

/// What a level of the stack is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Lobby,
    Storey,
    /// A landmark's sky floor, under a transfer beam.
    Sky,
    /// A tier's roof, the terrace the next tier stands on.
    Roof,
}

/// Everything a stand-in draws: the stack, whether its corners are lit, where
/// its storeys sit in the lit pattern, and what stands on its roof.
pub(super) struct Building<'a> {
    pub levels: &'a [Level],
    pub lines: bool,
    pub tower: far::Tower,
    /// The crown over the top plan.
    pub crown: Option<Crown>,
    /// The topper, and where it stands over the building's base.
    pub topper: Option<(Topper, [f64; 3])>,
    /// A tenement's roof services, standing on its roof.
    pub services: Vec<Service>,
}

/// An upright face between two plan points `a` and `b` (X/Z), from `y[0]` to
/// `y[1]`, facing away from the building's middle.
fn upright(a: [f64; 2], b: [f64; 2], y: [f64; 2]) -> Quad {
    let mid = DVec3::new(f64::midpoint(a[0], b[0]), 0.0, f64::midpoint(a[1], b[1]));
    facing(
        [
            [a[0], y[0], a[1]],
            [b[0], y[0], b[1]],
            [b[0], y[1], b[1]],
            [a[0], y[1], a[1]],
        ],
        mid,
    )
}

/// A plan point of `plan`, whose footprint corner stands at `origin` (X/Z),
/// from a point `[x, z]` in the frame of run `side`.
fn on_run(plan: &Plan, side: usize, x: f64, z: f64, origin: [f64; 2]) -> [f64; 2] {
    let point = plan.side(side).transform_point(DVec3::new(x, 0.0, z));
    [point.x + origin[0], point.z + origin[1]]
}

/// The bands round a footprint's outline `offset` in from its face, placed
/// with its corner at `origin`, from `y[0]` to `y[1]`.
fn round(plan: &Plan, offset: f64, origin: [f64; 2], y: [f64; 2]) -> Vec<Quad> {
    let outline: Vec<[f64; 2]> = plan
        .outline(offset)
        .into_iter()
        .map(|[x, z]| [x + origin[0], z + origin[1]])
        .collect();
    walls(&outline, y)
}

/// [`band`] round a footprint's outline `offset` in from its face.
fn lit_band(plan: &Plan, offset: f64, origin: [f64; 2], y: [f64; 2]) -> Vec<Quad> {
    let outline: Vec<[f64; 2]> = plan
        .outline(offset)
        .into_iter()
        .map(|[x, z]| [x + origin[0], z + origin[1]])
        .collect();
    band(&outline, y)
}

/// Each corner's light line from `y[0]` to `y[1]`, for the footprint whose
/// corner is at `origin`: the front of [`CORNER_LINE`] where it stands proud
/// of the chamfer, and its two sides back to the far faces, so a corner seen
/// edge on still shows the line's side as the near level's box does.
fn corner_lines(plan: &Plan, origin: [f64; 2], y: [f64; 2]) -> Vec<Quad> {
    let (w, d) = (plan.width, plan.depth);
    let m = plan.chamfer / 2.0;
    let along = CORNER_LINE[1][0];
    // A point `along` the chamfer and `out` of it, at the front-left corner.
    let at = |along: f64, out: f64| {
        [
            m + (along - out) / std::f64::consts::SQRT_2,
            m + (-along - out) / std::f64::consts::SQRT_2,
        ]
    };
    let front = CORNER_LINE[2][1];
    let corners = [
        at(-along, -INSET),
        at(-along, front),
        at(along, front),
        at(along, -INSET),
    ];
    let mut quads = Vec::with_capacity(12);
    for (flip_x, flip_z) in [(false, false), (true, false), (true, true), (false, true)] {
        let [back_left, left, right, back_right] = corners.map(|[x, z]| {
            [
                origin[0] + if flip_x { w - x } else { x },
                origin[1] + if flip_z { d - z } else { z },
            ]
        });
        let side = |from: [f64; 2], to: [f64; 2], outward: [f64; 2]| {
            facing(
                [
                    [from[0], y[0], from[1]],
                    [to[0], y[0], to[1]],
                    [to[0], y[1], to[1]],
                    [from[0], y[1], from[1]],
                ],
                DVec3::new(outward[0], 0.0, outward[1]),
            )
        };
        let across = [right[0] - left[0], right[1] - left[1]];
        quads.push(upright(left, right, y));
        quads.push(side(back_left, left, [-across[0], -across[1]]));
        quads.push(side(right, back_right, across));
    }
    quads
}

/// A run of storeys of one plan whose rows the far facade lays one a storey,
/// or one storey of another height laid as one row.
struct Segment {
    plan: &'static Plan,
    /// Bottom and top, in the part's frame.
    y: [f64; 2],
    /// The lit pattern's row of its first storey.
    row: i32,
    /// UV metres a metre of height is: one, or a storey over its height.
    scale: f64,
    lobby: bool,
}

/// The faces gathered so far, by what they wear.
#[derive(Default)]
struct Gather {
    /// Far facade faces by slot, with the UV transform that lays the window
    /// grid on them.
    facade: Vec<(&'static str, UvTransform, Vec<Quad>)>,
    /// Far facade faces read at the family's point of wall, by slot.
    solid: Vec<(Look, Vec<Quad>)>,
    far: FarShapes,
    shop: Vec<Quad>,
}

impl Gather {
    fn solid(&mut self, look: Look, quads: impl IntoIterator<Item = Quad>) {
        match self
            .solid
            .iter_mut()
            .find(|(have, _)| have.slot == look.slot)
        {
            Some((_, have)) => have.extend(quads),
            None => self.solid.push((look, quads.into_iter().collect())),
        }
    }
}

/// The UV transform that lays the far facade on run `side` of `plan`, whose
/// corner stands at `corner`: a repeat of four bays across, whatever the
/// run's own bay, counted from the run's first bay; a row a storey up from
/// `y0`, which is row `row`; and the window in bay `b` of a storey on run
/// `side` in class `2 side + b` modulo three, as the storey's own panes are.
fn run_uv(
    plan: &Plan,
    side: usize,
    corner: [f64; 2],
    y0: f64,
    row: i32,
    scale: f64,
) -> UvTransform {
    let (pitch, centres) = plan.bays(side);
    let start = on_run(plan, side, centres[0] - pitch / 2.0, 0.0, corner);
    let along = plan.side(side).rotation * DVec3::X;
    // Planar mapping reads U along X on a face that looks along Z, along Z on
    // one that looks along X, and V up.
    let (u0, sign) = if side.is_multiple_of(2) {
        (start[0], along.x.signum())
    } else {
        (start[1], along.z.signum())
    };
    let su = sign * BAY_UV / pitch;
    #[expect(clippy::cast_precision_loss, reason = "a side index under four")]
    let phase = (2 * side) as f64;
    UvTransform::IDENTITY.scaled([su, scale]).shifted([
        phase * BAY_UV - su * u0,
        f64::from(row) * STOREY - scale * y0,
    ])
}

/// The stand-in part `id` for `building`, from its base to the top of its
/// topper, and the height of its middle, where the part's origin is: place it
/// there.
///
/// # Errors
///
/// If the part does not validate, which would be a bug here.
#[expect(
    clippy::too_many_lines,
    reason = "one pass up the stack, level by level, gathering what each draws"
)]
pub(super) fn part(id: &str, building: &Building) -> Result<(Part, f64), ValidationError> {
    let levels = building.levels;
    let top = levels.last().map_or(0.0, |level| level.y + level.height);
    let middle = top / 2.0;
    let mut gather = Gather::default();
    let mut segments: Vec<Segment> = Vec::new();
    let mut storey = 0_u32;
    let mut tier_base = levels.first().map_or(0.0, |level| level.y) - middle;
    for level in levels {
        let plan = level.plan;
        let look = far::look(plan);
        let corner = [-plan.width / 2.0, -plan.depth / 2.0];
        let base = level.y - middle;
        if level.kind == Kind::Roof {
            // The tier's corners from its foot to the top of this roof's
            // parapet, the parapet over its runs, the terrace, the lit band
            // under the coping and the lit lines down the corners.
            let slab = base + ROOF_THICKNESS;
            let parapet = slab + PARAPET;
            let outline: Vec<[f64; 2]> = plan
                .outline(INSET)
                .into_iter()
                .map(|[x, z]| [x + corner[0], z + corner[1]])
                .collect();
            let sides = walls(&outline, [tier_base, parapet]);
            let parapets = walls(&outline, [base, parapet]);
            // Edges 0, 2, 4 and 6 are the corners; the odd ones the runs.
            gather.solid(
                look,
                sides
                    .iter()
                    .step_by(2)
                    .copied()
                    .chain(parapets.iter().skip(1).step_by(2).copied())
                    .chain(lid(&outline, slab)),
            );
            gather.far.crown.extend(lit_band(
                plan,
                -0.03,
                corner,
                [parapet - 0.18, parapet - 0.08],
            ));
            if building.lines {
                gather
                    .far
                    .crown
                    .extend(corner_lines(plan, corner, [tier_base, base]));
            }
            tier_base = base + level.height;
            continue;
        }
        let row = building.tower.row + i32::try_from(storey).unwrap_or(0);
        storey += 1;
        match (level.kind, segments.last_mut()) {
            (Kind::Storey, Some(last))
                if !last.lobby
                    && std::ptr::eq(last.plan, plan)
                    && (last.scale - 1.0).abs() < 1e-12
                    && (last.y[1] - base).abs() < 1e-9 =>
            {
                last.y[1] = base + level.height;
            }
            _ => segments.push(Segment {
                plan,
                y: [base, base + level.height],
                row,
                scale: STOREY / level.height,
                lobby: level.kind == Kind::Lobby,
            }),
        }
        if level.kind == Kind::Sky {
            // The transfer beam and its lit line.
            let beam = base + level.height;
            gather.solid(look, round(plan, -0.5, corner, [beam - 1.35, beam - 0.1]));
            gather
                .far
                .crown
                .extend(lit_band(plan, -0.52, corner, [beam - 0.7, beam - 0.52]));
        }
        if level.kind == Kind::Lobby {
            let front = Shopfront::of(plan, level.height);
            let on_front = |x0: f64, x1: f64, y0: f64, y1: f64, z: f64| {
                upright(
                    on_run(plan, 0, x0, z, corner),
                    on_run(plan, 0, x1, z, corner),
                    [base + y0, base + y1],
                )
            };
            // The front behind it all, then the shop glass, the fascia, the
            // dark glass over it, the neon under the fascia, the portal round
            // the door, the doorway and the canopy.
            let s = plan.run_start(INSET);
            gather.solid(
                look,
                [on_front(s, plan.width - s, 0.0, level.height, INSET)],
            );
            // The portal, the fascia and the dark glass over the shop are the
            // backing's colour this far off; the shop glass, its neon and the
            // canopy's top and nose are not.
            for (from, to) in front.spans {
                gather
                    .shop
                    .push(on_front(from, to, 0.0, front.transom, -PROUD));
                gather.far.crown.push(on_front(
                    from + 0.15,
                    to - 0.15,
                    front.transom - 0.05,
                    front.transom,
                    -0.26,
                ));
            }
            let (left, right) = (
                front.left - front.jamb - 1.0,
                front.right + front.jamb + 1.0,
            );
            let nose = -front.proud - front.reach - 0.2;
            let y = base + front.door + 0.6;
            let canopy = [
                upright(
                    on_run(plan, 0, left, nose, corner),
                    on_run(plan, 0, right, nose, corner),
                    [y, y + 0.25],
                ),
                facing(
                    [left, right, right, left]
                        .into_iter()
                        .zip([nose, nose, -front.proud, -front.proud])
                        .map(|(x, z)| {
                            let [x, z] = on_run(plan, 0, x, z, corner);
                            [x, y + 0.25, z]
                        })
                        .collect::<Vec<_>>()
                        .try_into()
                        .expect("four corners"),
                    DVec3::Y,
                ),
            ];
            gather.solid(look, canopy);
        }
    }
    // Each run of storeys on each side wears its family's facade, laid so
    // its rows are the storeys' rows of the lit pattern.
    for segment in &segments {
        let plan = segment.plan;
        let look = far::look(plan);
        let corner = [-plan.width / 2.0, -plan.depth / 2.0];
        let s = plan.run_start(INSET);
        for side in 0..4_usize {
            if segment.lobby && side == 0 {
                continue;
            }
            let length = if side.is_multiple_of(2) {
                plan.width
            } else {
                plan.depth
            };
            let quad = upright(
                on_run(plan, side, s, INSET, corner),
                on_run(plan, side, length - s, INSET, corner),
                segment.y,
            );
            let uv = run_uv(plan, side, corner, segment.y[0], segment.row, segment.scale);
            gather.facade.push((look.slot, uv, vec![quad]));
        }
    }
    // The crown on the last roof and the topper on the crown's deck.
    let top_plan = levels.last().map(|level| level.plan);
    if let (Some(kind), Some(plan)) = (building.crown, top_plan) {
        gather.far.extend(far_crown(plan, kind).moved([
            -plan.width / 2.0,
            top - middle,
            -plan.depth / 2.0,
        ]));
    }
    if let Some((topper, [x, y, z])) = building.topper {
        gather
            .far
            .extend(far_topper(topper).moved([x, y - middle, z]));
    }
    for service in &building.services {
        let shapes = match *service {
            Service::Access(x) => FarShapes {
                solid: block([x - 1.2, 0.0, -1.1], [x + 1.2, 2.5, 1.1]),
                ..FarShapes::default()
            },
            Service::Plant(x) => FarShapes {
                solid: roof_plant(x),
                ..FarShapes::default()
            },
        };
        gather.far.extend(shapes.moved([0.0, top - middle, 0.0]));
    }
    let steel = std::mem::take(&mut gather.far.steel);
    if let Some(plan) = top_plan {
        let solid = std::mem::take(&mut gather.far.solid);
        gather.solid(far::look(plan), solid);
    }

    let mut part = Part::builder(id).collated();
    for (index, (slot, uv, quads)) in gather.facade.into_iter().enumerate() {
        part = part.element(
            Element::new(format!("f{index}"), Geometry::facets(quads), slot)
                .uv_transform(uv)
                .occlusion(FACE_SHADE)
                .far(),
        );
    }
    // Read at one point: the faces' own planar UVs shrunk to nothing, near
    // the UVs of the tower's facade, so the mesh's UVs quantise over a
    // tower's height and not the city's. The steel swatch is in the first row
    // of a repeat.
    let near = |[u, v]: [f64; 2], rows: i32| {
        UvTransform::IDENTITY
            .scaled([1e-4, 1e-4])
            .shifted([u, f64::from(rows) * STOREY + v])
    };
    let repeat = i32::try_from(far::LIGHTS.cells[1]).unwrap_or(1);
    let first = building.tower.row.div_euclid(repeat) * repeat;
    let steel_look = top_plan.map(far::look);
    for (look, quads) in gather.solid {
        part = part.element(
            Element::new(
                format!("s-{}", look.slot),
                Geometry::facets(quads),
                look.slot,
            )
            .uv_transform(near(look.wall_point(), first))
            .occlusion(FACE_SHADE)
            .far(),
        );
    }
    if let (Some(look), false) = (steel_look, steel.is_empty()) {
        part = part.element(
            Element::new("steel", Geometry::facets(steel), look.slot)
                .uv_transform(near(look.steel_point(), first))
                .occlusion(FACE_SHADE)
                .far(),
        );
    }
    for (name, slot, quads) in [
        ("lit", "crown", gather.far.crown),
        ("lamps", "light", gather.far.light),
        ("screen", "holo", gather.far.holo),
    ] {
        if !quads.is_empty() {
            part = part.element(Element::new(name, Geometry::facets(quads), slot).far());
        }
    }
    if !gather.shop.is_empty() {
        part = part.element(
            Element::new("shop", Geometry::facets(gather.shop), "shop")
                .occlusion(SHOP_SHADE)
                .far(),
        );
    }
    Ok((part.build()?, middle))
}

/// The stand-in's placement: at the middle of the building whose base is
/// `base`, `middle` above it, replacing `replaces`. Its faces are the
/// building's mass, so it casts the building's shadow in their place.
pub(super) fn instance(
    id: &str,
    part: &str,
    base: Pose,
    middle: f64,
    replaces: Vec<String>,
) -> Instance {
    Instance::new(id, part)
        .placed(base.compose(Pose::at([0.0, middle, 0.0])))
        .stand_in(
            StandIn::from_size(FROM)
                .replacing(replaces)
                .casting_shadow(),
        )
}

#[cfg(test)]
mod tests {
    use ashlar::LodPolicy;

    use super::*;

    #[test]
    fn the_stand_in_is_drawn_at_the_default_ladders_last_level_only() {
        let ladder = LodPolicy::ladder();
        let standin = StandIn::from_size(FROM);
        for (index, level) in ladder.iter().enumerate() {
            assert_eq!(
                standin.starts_at(level),
                index + 1 == ladder.len(),
                "level {index}"
            );
        }
    }

    #[test]
    fn faces_face_out_and_lids_up() {
        let ring = [[1.0, -1.0], [1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0]];
        for quad in walls(&ring, [0.0, 2.0]).into_iter().chain(lid(&ring, 2.0)) {
            Geometry::facets([quad]).check().expect("a valid facet");
            let c = quad.map(DVec3::from_array);
            let normal = (c[2] - c[0]).cross(c[3] - c[1]);
            let middle = (c[0] + c[2]) / 2.0;
            let out = DVec3::new(middle.x, if middle.y > 1.9 { 1.0 } else { 0.0 }, middle.z);
            assert!(normal.dot(out) > 0.0, "{quad:?}");
        }
        for topper in [
            Topper::Spire,
            Topper::Mast,
            Topper::Helipad,
            Topper::Plant,
            Topper::Dish,
            Topper::Antennas,
            Topper::Billboard,
            Topper::Tank,
        ] {
            let far = far_topper(topper);
            for quads in [far.solid, far.steel, far.light, far.holo] {
                if quads.is_empty() {
                    continue;
                }
                Geometry::facets(quads)
                    .check()
                    .expect("a topper's faces are valid");
            }
        }
    }
}
