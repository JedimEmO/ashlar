//! Arrangements: how several things sit on one surface.
//!
//! An arrangement works in the surface's own frame: X across, Z deep with +Z toward the
//! front, +Y up, the origin in the middle of the rectangle. It asks the kit for each role's
//! family, draws a request from the stream it is given, packs footprints and returns poses.
//! It never makes a thing: a footprint is enough to pack, and making is
//! [`apply`](crate::apply())'s.
//!
//! Every pose keeps the thing's whole footprint box inside the surface and under its
//! headroom; a thing that does not fit is left out, never shrunk.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "plan points, corners and sizes, named as the drawings name them"
)]

use std::collections::BTreeMap;
use std::f64::consts::PI;

use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::{Pose, SocketSurface, ValidationError};

use crate::family::{FLAT, Family, HUNG, Kit, LEANING, REST, ThingRequest, UPRIGHT};
use crate::id::SplitMix64;

/// How far a row's book may stand off the back edge, before tidiness.
const ROW_DEPTH_JITTER: f64 = 0.012;
/// The least gap between two things in a row.
const ROW_MIN_GAP: f64 = 0.001;
/// What a leaning book keeps off its neighbour, so the two never share a face.
const LEAN_CLEARANCE: f64 = 0.0005;
/// The lean of a book at the end of a row, radians.
const LEAN_ANGLE: [f64; 2] = [0.14, 0.35];
/// How far a stack or a single thing drifts off its spot, before tidiness.
const DRIFT: f64 = 0.02;
/// How far apart the spots a stack or a single thing is tried at stand, along the surface.
const SPOT_STEP: f64 = 0.05;
/// How far a place setting turns off true, before tidiness.
const SETTING_TURN: f64 = 0.06;
/// The gap between centrepieces.
const CENTRE_GAP: f64 = 0.06;
/// How far apart the places a centrepiece is tried at stand, along the middle line.
const CENTRE_STEP: f64 = 0.025;
/// Draws a row may fail before it is done.
const ROW_FAILURES: u32 = 3;
/// Places a scattered thing is tried at.
const SCATTER_TRIES: u32 = 16;
/// Slack in every fit test, metres.
const EPS: f64 = 1e-6;
/// How close in height a piled thing's base is to a top under it to rest on it, metres.
const ON_TOP: f64 = 0.002;
/// The gap between two cells of a fill's grid, metres.
const FILL_GAP: f64 = 0.005;
/// The most a thing in a fill turns off true, radians, before tidiness.
const FILL_TURN: f64 = 0.3;

/// How several things sit on one surface.
#[derive(Clone, Debug, PartialEq)]
pub enum Arrangement {
    /// Upright along the surface's X, backs to its back edge: books on a shelf. `fill` the
    /// share of the width used, `gap` the space between neighbours, `lean` the chance the
    /// row ends in one leaning on its neighbour, `lying` the chance a gap holds a short stack.
    Row {
        /// The role each thing plays.
        role: String,
        /// `[min, max]` share of the width the row takes.
        fill: [f64; 2],
        /// `[min, max]` metres between neighbours; at least 1 mm.
        gap: [f64; 2],
        /// The chance the row ends in a leaning thing.
        lean: f64,
        /// The chance a gap holds a short stack lying flat.
        lying: f64,
    },
    /// Lying one on another, largest at the bottom, each turned up to `skew` radians.
    Stack {
        /// The role each thing plays.
        role: String,
        /// `[fewest, most]` in the stack.
        count: [u32; 2],
        /// The most a thing turns off the one below, radians.
        skew: f64,
    },
    /// A setting at each of the host's sockets named `{seat}-{n}`, and a centrepiece.
    Settings {
        /// The prefix of the seat sockets: `seat` for `seat-0`, `seat-1`.
        seat: String,
        /// What each setting holds, from the seat.
        setting: Vec<SettingItem>,
        /// Roles set down the middle of the surface, side by side, each slid along the
        /// middle line to the nearest free place when a setting is in its way.
        centre: Vec<String>,
    },
    /// One thing in a state, turned up to `turn` radians.
    Single {
        /// The role it plays.
        role: String,
        /// The state it is asked in: `state = open`.
        state: BTreeMap<String, String>,
        /// The most it turns off true, radians.
        turn: f64,
    },
    /// Things spread over the surface, no two closer than `spacing`.
    Scatter {
        /// Roles and their weights.
        roles: Vec<(String, f64)>,
        /// `[fewest, most]` tried.
        count: [u32; 2],
        /// The least distance between two things' middles, metres.
        spacing: f64,
    },
    /// Things stacked without physics: the bottom layer packed along the back edge with `gap`,
    /// each layer above set on two below, centred over their join, kept only when at least
    /// `support` of its footprint lies on what is under it. Largest first in each layer. Sacks,
    /// crates, bales, barrels. Each is asked in [`FLAT`] where its family says how it rests.
    Pile {
        /// Roles and their weights.
        roles: Vec<(String, f64)>,
        /// `[fewest, most]` drawn.
        count: [u32; 2],
        /// The most layers, the bottom one included: 1 to 4.
        layers: u32,
        /// `0..=1`: the least share of a thing's footprint that rests on what is under it.
        support: f64,
        /// `[min, max]` metres between neighbours in a layer; at least 1 mm.
        gap: [f64; 2],
    },
    /// Things stood on their foot end and tipped back against the surface's back edge (a wall)
    /// by an angle in `angle` (radians from upright), side by side with `gap`. Each is asked in
    /// `rest = lean` ([`LEANING`]); the top's back edge touches the back plane within 2 mm,
    /// the foot lies inside the surface, and the top stays under `clear`. Ladders, brooms,
    /// tools, planks.
    Lean {
        /// Roles and their weights.
        roles: Vec<(String, f64)>,
        /// `[fewest, most]` drawn.
        count: [u32; 2],
        /// `[min, max]` radians from upright, within `[0, 0.6]`.
        angle: [f64; 2],
        /// `[min, max]` metres between neighbours; at least 1 mm.
        gap: [f64; 2],
    },
    /// One thing at each of the host's sockets named `{hooks}{n}`, with the chance `chance` each,
    /// asked in `rest = hung` ([`HUNG`]) with its [`Family::hook`] point on the socket's origin,
    /// its back to the socket's -Z. A family with no hook is left out. The hooks come in
    /// [`Around::hooks`]; a hung thing hangs below its hook and is not kept to the surface.
    Hang {
        /// Roles and their weights.
        roles: Vec<(String, f64)>,
        /// The prefix of the hook sockets: `peg-` for `peg-0`, `peg-1`.
        hooks: String,
        /// `0..=1`: the chance each hook is used.
        chance: f64,
    },
    /// Small things packed inside a container's surface on a jittered grid; `heap` adds a second
    /// layer in the first's hollows up to the surface's `clear`. Loaves in a basket, bottles in a
    /// crate, goods on a stall. The second layer rests on the tops of the first, at the
    /// corners where four (or two, at the side) of the grid's cells meet.
    Fill {
        /// Roles and their weights.
        roles: Vec<(String, f64)>,
        /// `[fewest, most]` drawn.
        count: [u32; 2],
        /// Whether a second layer is heaped on the first.
        heap: bool,
    },
}

/// One item of a place setting: a role and where it goes from the seat, metres, `[x, z]`.
///
/// A seat socket stands at the edge of the surface where someone sits, +Z pointing into the
/// surface and +X to the sitter's left. `at` is where the item's middle goes in that frame;
/// at `turn` zero the item's front faces the sitter.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingItem {
    /// The role it plays.
    pub role: String,
    /// Its middle, `[x, z]` in the seat's frame.
    pub at: [f64; 2],
    /// Radians about +Y off facing the sitter.
    pub turn: f64,
}

/// One thing an arrangement put down, in the surface's frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Arranged {
    /// The role it plays.
    pub role: String,
    /// What to ask its family for. Its seed is already folded to the family's variants, so
    /// the thing drawn is the one whose footprint was packed.
    pub request: ThingRequest,
    /// The draw before the fold: seeds the look of an instanced placement, so copies of one
    /// variant differ in tint and wear.
    pub look: u64,
    /// Where its origin stands, surface frame.
    pub pose: Pose,
    /// Its place in the arrangement's order; an id's `#k`.
    pub index: u32,
}

/// What else an arrangement needs to know about where it goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Around {
    /// The host's seat frames for [`Arrangement::Settings`], in the surface's frame, in
    /// seat order.
    pub seats: Vec<Pose>,
    /// Plan quads already taken on the surface (a candle, an earlier rule's things),
    /// `[x, z]` in the surface's frame.
    pub taken: Vec<[[f64; 2]; 4]>,
    /// The host's hook frames for [`Arrangement::Hang`], in the surface's frame, in hook
    /// order.
    pub hooks: Vec<Pose>,
}

/// Arrange on `surface`. `tidiness` (`0..=1`) scales every jitter, skew and lean down.
///
/// # Errors
///
/// See [`arrange_around`].
pub fn arrange(
    arrangement: &Arrangement,
    surface: &SocketSurface,
    kit: &Kit,
    tidiness: f64,
    rng: &mut SplitMix64,
) -> Result<Vec<Arranged>, ValidationError> {
    arrange_around(arrangement, surface, &Around::default(), kit, tidiness, rng)
}

/// Arrange on `surface`, keeping off what `around` says is taken and setting places at its
/// seats. `tidiness` (`0..=1`) scales every jitter, skew and lean down.
///
/// # Errors
///
/// At `arrangement`: a role the kit does not have, a share or chance outside `0..=1`, a
/// count whose fewest is more than its most, or a negative or non-finite distance; at
/// `tidiness`, one outside `0..=1`.
pub fn arrange_around(
    arrangement: &Arrangement,
    surface: &SocketSurface,
    around: &Around,
    kit: &Kit,
    tidiness: f64,
    rng: &mut SplitMix64,
) -> Result<Vec<Arranged>, ValidationError> {
    check(arrangement, kit, "arrangement")?;
    if !(tidiness.is_finite() && (0.0..=1.0).contains(&tidiness)) {
        return Err(refused(
            "tidiness",
            format!("tidiness is within 0..=1, not {tidiness}"),
        ));
    }
    let mut out = Packing {
        surface,
        taken: around
            .taken
            .iter()
            .map(|q| q.map(DVec2::from_array))
            .collect(),
        mess: 1.0 - tidiness,
        placed: Vec::new(),
    };
    match arrangement {
        Arrangement::Row {
            role,
            fill,
            gap,
            lean,
            lying,
        } => out.row(kit, role, *fill, *gap, *lean, *lying, rng),
        Arrangement::Stack { role, count, skew } => {
            let n = rng.between(count[0], count[1]);
            out.stack(kit, role, n, *skew, rng);
        }
        Arrangement::Settings {
            setting, centre, ..
        } => out.settings(kit, &around.seats, setting, centre, rng),
        Arrangement::Single { role, state, turn } => out.single(kit, role, state, *turn, rng),
        Arrangement::Scatter {
            roles,
            count,
            spacing,
        } => out.scatter(kit, roles, *count, *spacing, rng),
        Arrangement::Pile {
            roles,
            count,
            layers,
            support,
            gap,
        } => out.pile(kit, roles, *count, *layers, *support, *gap, rng),
        Arrangement::Lean {
            roles,
            count,
            angle,
            gap,
        } => out.lean(kit, roles, *count, *angle, *gap, rng),
        Arrangement::Hang { roles, chance, .. } => {
            out.hang(kit, roles, &around.hooks, *chance, rng);
        }
        Arrangement::Fill { roles, count, heap } => out.fill(kit, roles, *count, *heap, rng),
    }
    Ok(out
        .placed
        .into_iter()
        .enumerate()
        .map(|(index, (mut arranged, _))| {
            arranged.index = u32::try_from(index).unwrap_or(u32::MAX);
            arranged
        })
        .collect())
}

/// Every role of an arrangement.
pub(crate) fn roles(arrangement: &Arrangement) -> Vec<&str> {
    match arrangement {
        Arrangement::Row { role, .. }
        | Arrangement::Stack { role, .. }
        | Arrangement::Single { role, .. } => vec![role.as_str()],
        Arrangement::Settings {
            setting, centre, ..
        } => setting
            .iter()
            .map(|item| item.role.as_str())
            .chain(centre.iter().map(String::as_str))
            .collect(),
        Arrangement::Scatter { roles, .. }
        | Arrangement::Pile { roles, .. }
        | Arrangement::Lean { roles, .. }
        | Arrangement::Hang { roles, .. }
        | Arrangement::Fill { roles, .. } => roles.iter().map(|(role, _)| role.as_str()).collect(),
    }
}

/// The arrangement with every count's most scaled by `density`, never under its fewest.
pub(crate) fn thinned(arrangement: &Arrangement, density: f64) -> Arrangement {
    let scale = |[lo, hi]: [u32; 2]| {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a count of at most a few dozen, rounded, and density is within 0..=1"
        )]
        let most = (f64::from(hi) * density).round() as u32;
        [lo, most.max(lo)]
    };
    let mut thinned = arrangement.clone();
    match &mut thinned {
        Arrangement::Stack { count, .. }
        | Arrangement::Scatter { count, .. }
        | Arrangement::Pile { count, .. }
        | Arrangement::Lean { count, .. }
        | Arrangement::Fill { count, .. } => {
            *count = scale(*count);
        }
        _ => {}
    }
    thinned
}

/// Check an arrangement's numbers and roles at `path`.
pub(crate) fn check(
    arrangement: &Arrangement,
    kit: &Kit,
    path: &str,
) -> Result<(), ValidationError> {
    for role in roles(arrangement) {
        if kit.get(role).is_none() {
            return Err(refused(
                &format!("{path}.role"),
                format!("the kit has no family for the role {role:?}"),
            ));
        }
    }
    let share = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
    let metres = |v: f64| v.is_finite() && v >= 0.0;
    let gaps = |[lo, hi]: [f64; 2]| lo.is_finite() && hi.is_finite() && lo >= 0.001 && lo <= hi;
    let weighted = |roles: &[(String, f64)]| {
        roles.iter().all(|(_, weight)| metres(*weight))
            && roles.iter().any(|(_, weight)| *weight > 0.0)
    };
    let ok = match arrangement {
        Arrangement::Row {
            fill,
            gap,
            lean,
            lying,
            ..
        } => {
            share(fill[0])
                && share(fill[1])
                && fill[0] <= fill[1]
                && metres(gap[0])
                && metres(gap[1])
                && gap[0] <= gap[1]
                && share(*lean)
                && share(*lying)
        }
        Arrangement::Stack { count, skew, .. } => count[0] <= count[1] && metres(*skew),
        Arrangement::Settings { setting, .. } => setting
            .iter()
            .all(|item| item.at.iter().all(|v| v.is_finite()) && item.turn.is_finite()),
        Arrangement::Single { turn, .. } => metres(*turn),
        Arrangement::Scatter {
            roles,
            count,
            spacing,
        } => count[0] <= count[1] && metres(*spacing) && weighted(roles),
        Arrangement::Pile {
            roles,
            count,
            layers,
            support,
            gap,
        } => {
            count[0] <= count[1]
                && (1..=4).contains(layers)
                && share(*support)
                && gaps(*gap)
                && weighted(roles)
        }
        Arrangement::Lean {
            roles,
            count,
            angle,
            gap,
        } => {
            count[0] <= count[1]
                && angle
                    .iter()
                    .all(|a| a.is_finite() && (0.0..=0.6).contains(a))
                && angle[0] <= angle[1]
                && gaps(*gap)
                && weighted(roles)
        }
        Arrangement::Hang {
            roles,
            hooks,
            chance,
        } => !hooks.trim().is_empty() && share(*chance) && weighted(roles),
        Arrangement::Fill { roles, count, .. } => count[0] <= count[1] && weighted(roles),
    };
    if ok {
        Ok(())
    } else {
        Err(refused(
            path,
            format!(
                "shares and chances are within 0..=1, counts run fewest to most, distances are finite and not negative, a pile has 1 to 4 layers, a lean leans 0 to 0.6 radians, gaps are at least 1 mm and some role weighs more than nothing: {arrangement:?}"
            ),
        ))
    }
}

pub(crate) fn refused(path: &str, reason: String) -> ValidationError {
    ValidationError {
        path: path.to_owned(),
        reason,
    }
}

/// The eight corners of a footprint box `[across, up, deep]` standing at `pose`: the
/// thing's own frame has the box over `x` in `[-across/2, across/2]`, `y` in `[0, up]` and
/// `z` in `[0, deep]`.
#[must_use]
pub fn footprint_corners(footprint: [f64; 3], pose: Pose) -> [DVec3; 8] {
    let [a, u, d] = footprint;
    let mut corners = [DVec3::ZERO; 8];
    for (k, corner) in corners.iter_mut().enumerate() {
        let local = DVec3::new(
            if k & 1 == 0 { -a * 0.5 } else { a * 0.5 },
            if k & 2 == 0 { 0.0 } else { u },
            if k & 4 == 0 { 0.0 } else { d },
        );
        *corner = pose.transform_point(local);
    }
    corners
}

/// The plan quad a footprint covers at `pose`, `[x, z]`: its base rectangle when the pose
/// only turns about +Y, the bounding rectangle of all its corners otherwise.
#[must_use]
pub fn plan_quad(footprint: [f64; 3], pose: Pose) -> [DVec2; 4] {
    let corners = footprint_corners(footprint, pose);
    let up = pose.rotation * DVec3::Y;
    if (up.y - 1.0).abs() < 1e-9 {
        // Base corners in order round the rectangle: 0, 1, 5, 4.
        [0, 1, 5, 4].map(|k| DVec2::new(corners[k].x, corners[k].z))
    } else {
        let (lo, hi) = corners.iter().fold(
            (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
            |(lo, hi), c| {
                let p = DVec2::new(c.x, c.z);
                (lo.min(p), hi.max(p))
            },
        );
        [lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)]
    }
}

/// Whether a footprint at `pose` lies inside `surface` and under its headroom.
#[must_use]
pub fn fits(footprint: [f64; 3], pose: Pose, surface: &SocketSurface) -> bool {
    fits_within(footprint, pose, surface, EPS)
}

/// [`fits`], with `slack` metres allowed past every bound.
#[must_use]
pub fn fits_within(footprint: [f64; 3], pose: Pose, surface: &SocketSurface, slack: f64) -> bool {
    let [w, d] = surface.size;
    let clear = surface.clear.unwrap_or(f64::INFINITY);
    footprint_corners(footprint, pose).iter().all(|c| {
        c.x.abs() <= w * 0.5 + slack
            && c.z.abs() <= d * 0.5 + slack
            && c.y >= -slack
            && c.y <= clear + slack
    })
}

/// Whether two convex quads share area; touching is not sharing.
#[must_use]
pub fn quads_overlap(a: &[DVec2; 4], b: &[DVec2; 4]) -> bool {
    let axes = |q: &[DVec2; 4]| -> [DVec2; 4] {
        std::array::from_fn(|k| {
            let e = q[(k + 1) % 4] - q[k];
            DVec2::new(-e.y, e.x).normalize_or_zero()
        })
    };
    for axis in axes(a).into_iter().chain(axes(b)) {
        if axis == DVec2::ZERO {
            continue;
        }
        let span = |q: &[DVec2; 4]| {
            q.iter()
                .map(|p| p.dot(axis))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v), hi.max(v))
                })
        };
        let (x, y) = (span(a), span(b));
        if x.1 <= y.0 + 1e-6 || y.1 <= x.0 + 1e-6 {
            return false;
        }
    }
    true
}

/// A pose turned `yaw` about +Y whose footprint's middle stands at `[x, y, z]`.
fn centred(footprint: [f64; 3], at: DVec3, yaw: f64) -> Pose {
    let rotation = DQuat::from_rotation_y(yaw);
    Pose {
        translation: at - rotation * DVec3::new(0.0, 0.0, footprint[2] * 0.5),
        rotation,
    }
}

/// What an arrangement has put down so far.
struct Packing<'a> {
    surface: &'a SocketSurface,
    taken: Vec<[DVec2; 4]>,
    mess: f64,
    placed: Vec<(Arranged, [DVec2; 4])>,
}

impl Packing<'_> {
    /// A request for `family` playing `role`, with the params the kit gives the role, in
    /// `state` and resting as `rest` if the family declares how it rests, and the draw its
    /// look is seeded by.
    ///
    /// The request's seed is the draw folded to the family's variants. However the game
    /// later draws the thing, merged, instanced or unique, it draws this request, so the
    /// footprint packed here is the size of what is drawn: a book stacked on a variant of
    /// another rests on that variant's top, not on the top of a book nobody made.
    fn request(
        kit: &Kit,
        role: &str,
        family: &dyn Family,
        state: &BTreeMap<String, String>,
        rest: Option<&str>,
        rng: &mut SplitMix64,
    ) -> (ThingRequest, u64) {
        let draw = rng.next_u64();
        let mut request = ThingRequest::seeded(draw % u64::from(family.variants().max(1)));
        if let Some(params) = kit.params_of(role) {
            request.params.clone_from(params);
        }
        request.state.clone_from(state);
        if let Some(rest) = rest
            && family.states().iter().any(|spec| spec.name == REST)
        {
            request.state.insert(REST.to_owned(), rest.to_owned());
        }
        (request, draw)
    }

    /// Whether a footprint at `pose` fits the surface and keeps off everything taken and
    /// everything already put down.
    fn free(&self, footprint: [f64; 3], pose: Pose, against_placed: bool) -> bool {
        if !fits(footprint, pose, self.surface) {
            return false;
        }
        let quad = plan_quad(footprint, pose);
        let on_taken = self.taken.iter().any(|other| quads_overlap(&quad, other));
        let on_placed = against_placed
            && self
                .placed
                .iter()
                .any(|(_, other)| quads_overlap(&quad, other));
        !on_taken && !on_placed
    }

    fn put(
        &mut self,
        role: &str,
        request: ThingRequest,
        look: u64,
        footprint: [f64; 3],
        pose: Pose,
    ) {
        let quad = plan_quad(footprint, pose);
        self.placed.push((
            Arranged {
                role: role.to_owned(),
                request,
                look,
                pose,
                index: 0,
            },
            quad,
        ));
    }

    #[allow(clippy::too_many_arguments, reason = "the row's own five numbers")]
    fn row(
        &mut self,
        kit: &Kit,
        role: &str,
        fill: [f64; 2],
        gap: [f64; 2],
        lean: f64,
        lying: f64,
        rng: &mut SplitMix64,
    ) {
        let Some(family) = kit.get(role).cloned() else {
            return;
        };
        let [w, d] = self.surface.size;
        let (left, back) = (-w * 0.5, -d * 0.5);
        let limit = left + w * rng.range(fill[0], fill[1]);
        let none = BTreeMap::new();
        let mut x = left;
        let mut failures = 0;
        // The last upright thing: its right edge and its height, for a lean.
        let mut last: Option<(f64, f64)> = None;
        while failures < ROW_FAILURES {
            let spacing = if self.placed.is_empty() {
                0.0
            } else {
                (gap[0] + (gap[1] - gap[0]) * rng.unit() * self.mess).max(ROW_MIN_GAP)
            };
            if last.is_some() && rng.chance(lying) {
                let before = self.placed.len();
                let start = x + spacing;
                let count = rng.between(2, 3);
                let mut height = 0.0;
                let mut widest: f64 = 0.0;
                for _ in 0..count {
                    let (request, look) =
                        Self::request(kit, role, family.as_ref(), &none, Some(FLAT), rng);
                    let footprint = family.footprint(&request);
                    let pose = Pose::at([start + footprint[0] * 0.5, height, back]);
                    if start + footprint[0] > limit || !self.free(footprint, pose, height == 0.0) {
                        break;
                    }
                    self.put(role, request, look, footprint, pose);
                    height += footprint[1];
                    widest = widest.max(footprint[0]);
                }
                if self.placed.len() > before {
                    x = start + widest;
                    last = None;
                    continue;
                }
            }
            let (request, look) =
                Self::request(kit, role, family.as_ref(), &none, Some(UPRIGHT), rng);
            let footprint = family.footprint(&request);
            let start = x + spacing;
            if start + footprint[0] > limit + EPS {
                break;
            }
            let depth =
                (rng.unit() * ROW_DEPTH_JITTER * self.mess).min((d - footprint[2]).max(0.0));
            let pose = Pose::at([start + footprint[0] * 0.5, 0.0, back + depth]);
            if self.free(footprint, pose, true) {
                self.put(role, request, look, footprint, pose);
                last = Some((start + footprint[0], footprint[1]));
            } else {
                failures += 1;
                last = None;
            }
            x = start + footprint[0];
        }
        if let Some((neighbour, below)) = last
            && rng.chance(lean * self.mess)
        {
            let (request, look) =
                Self::request(kit, role, family.as_ref(), &none, Some(UPRIGHT), rng);
            let footprint = family.footprint(&request);
            let angle = rng.range(LEAN_ANGLE[0], LEAN_ANGLE[1]);
            let [across, up, _] = footprint;
            // The pivot is the bottom edge on the neighbour's side. The face rests on the
            // neighbour's top corner, or its top corner rests on the neighbour's face.
            let pivot = neighbour + LEAN_CLEARANCE + (up * angle.sin()).min(below * angle.tan());
            let rotation = DQuat::from_rotation_z(angle);
            let pose = Pose {
                translation: DVec3::new(
                    pivot + across * 0.5 * angle.cos(),
                    across * 0.5 * angle.sin(),
                    back,
                ),
                rotation,
            };
            // The lean is placed against its neighbour by construction; only what is taken
            // and the surface's bounds can refuse it.
            if self.free(footprint, pose, false) {
                self.put(role, request, look, footprint, pose);
            }
        }
    }

    /// The spots a stack or a single thing is tried at, in order: the middle, then
    /// [`SPOT_STEP`] either side of it, and so on out to the ends, each drifted by the mess.
    fn spots(&self, rng: &mut SplitMix64) -> Vec<DVec2> {
        let w = self.surface.size[0];
        let drift = DVec2::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)) * DRIFT * self.mess;
        let mut spots = vec![drift];
        let mut out = SPOT_STEP;
        while out <= w * 0.5 {
            spots.push(DVec2::new(-out, 0.0) + drift);
            spots.push(DVec2::new(out, 0.0) + drift);
            out += SPOT_STEP;
        }
        spots
    }

    fn stack(&mut self, kit: &Kit, role: &str, count: u32, skew: f64, rng: &mut SplitMix64) {
        let Some(family) = kit.get(role).cloned() else {
            return;
        };
        let none = BTreeMap::new();
        let mut items: Vec<(ThingRequest, [f64; 3], u64)> = (0..count)
            .map(|_| {
                let (request, look) =
                    Self::request(kit, role, family.as_ref(), &none, Some(FLAT), rng);
                let footprint = family.footprint(&request);
                (request, footprint, look)
            })
            .collect();
        // Largest at the bottom; a stable sort keeps equal ones in draw order.
        items.sort_by(|a, b| (b.1[0] * b.1[2]).total_cmp(&(a.1[0] * a.1[2])));
        let turns: Vec<f64> = items
            .iter()
            .map(|_| rng.range(-skew, skew) * self.mess)
            .collect();
        let spots = self.spots(rng);
        let Some(((_, footprint, _), turn)) = items.first().zip(turns.first()) else {
            return;
        };
        let Some(spot) = spots.into_iter().find(|spot| {
            self.free(
                *footprint,
                centred(*footprint, DVec3::new(spot.x, 0.0, spot.y), *turn),
                true,
            )
        }) else {
            return;
        };
        let mut height = 0.0;
        for ((request, footprint, look), turn) in items.into_iter().zip(turns) {
            let pose = centred(footprint, DVec3::new(spot.x, height, spot.y), turn);
            // Above the bottom one, a thing only has to fit the surface: it lies on the
            // one below, not beside it.
            let fits_here = if height == 0.0 {
                self.free(footprint, pose, true)
            } else {
                fits(footprint, pose, self.surface)
            };
            if !fits_here {
                break;
            }
            self.put(role, request, look, footprint, pose);
            height += footprint[1];
        }
    }

    fn single(
        &mut self,
        kit: &Kit,
        role: &str,
        state: &BTreeMap<String, String>,
        turn: f64,
        rng: &mut SplitMix64,
    ) {
        let Some(family) = kit.get(role).cloned() else {
            return;
        };
        let (request, look) = Self::request(kit, role, family.as_ref(), state, None, rng);
        let footprint = family.footprint(&request);
        let yaw = rng.range(-turn, turn) * self.mess;
        let spots = self.spots(rng);
        if let Some(pose) = spots
            .into_iter()
            .map(|spot| centred(footprint, DVec3::new(spot.x, 0.0, spot.y), yaw))
            .find(|pose| self.free(footprint, *pose, true))
        {
            self.put(role, request, look, footprint, pose);
        }
    }

    fn settings(
        &mut self,
        kit: &Kit,
        seats: &[Pose],
        setting: &[SettingItem],
        centre: &[String],
        rng: &mut SplitMix64,
    ) {
        let none = BTreeMap::new();
        for seat in seats {
            let forward = seat.rotation * DVec3::Z;
            let seat_yaw = forward.x.atan2(forward.z);
            for item in setting {
                let Some(family) = kit.get(&item.role).cloned() else {
                    continue;
                };
                let (request, look) =
                    Self::request(kit, &item.role, family.as_ref(), &none, None, rng);
                let footprint = family.footprint(&request);
                let jitter = rng.range(-SETTING_TURN, SETTING_TURN) * self.mess;
                let at = seat.transform_point(DVec3::new(item.at[0], 0.0, item.at[1]));
                let pose = centred(
                    footprint,
                    DVec3::new(at.x, 0.0, at.z),
                    seat_yaw + PI + item.turn + jitter,
                );
                if self.free(footprint, pose, false) {
                    self.put(&item.role, request, look, footprint, pose);
                }
            }
        }
        let pieces: Vec<(&str, std::sync::Arc<dyn Family>)> = centre
            .iter()
            .filter_map(|role| kit.get(role).map(|family| (role.as_str(), family.clone())))
            .collect();
        let drawn: Vec<(&str, ThingRequest, [f64; 3], u64)> = pieces
            .iter()
            .map(|(role, family)| {
                let (request, look) = Self::request(kit, role, family.as_ref(), &none, None, rng);
                let footprint = family.footprint(&request);
                (*role, request, footprint, look)
            })
            .collect();
        let gaps = drawn.iter().skip(1).map(|_| CENTRE_GAP).sum::<f64>();
        let total: f64 = drawn.iter().map(|(_, _, f, _)| f[0]).sum::<f64>() + gaps;
        let half = self.surface.size[0] * 0.5;
        let mut x = -total * 0.5;
        for (role, request, footprint, look) in drawn {
            // Side by side down the middle, or, where a setting's cup or plate is in the
            // way, the nearest free place along the middle line: on a table laid for six
            // the settings leave no room for the row as a whole.
            let middle = x + footprint[0] * 0.5;
            let steps = (half / CENTRE_STEP).ceil().clamp(0.0, 1e4);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a table's width in 25 mm steps, clamped"
            )]
            let steps = steps as u32 * 2 + 1;
            let found = (0..steps)
                .map(|k: u32| {
                    f64::from(k.div_ceil(2))
                        * CENTRE_STEP
                        * if k.is_multiple_of(2) { 1.0 } else { -1.0 }
                })
                .take_while(|offset| offset.abs() <= half)
                .map(|offset| centred(footprint, DVec3::new(middle + offset, 0.0, 0.0), 0.0))
                .find(|pose| self.free(footprint, *pose, true));
            if let Some(pose) = found {
                self.put(role, request, look, footprint, pose);
            }
            x += footprint[0] + CENTRE_GAP;
        }
    }

    fn scatter(
        &mut self,
        kit: &Kit,
        roles: &[(String, f64)],
        count: [u32; 2],
        spacing: f64,
        rng: &mut SplitMix64,
    ) {
        let none = BTreeMap::new();
        let total: f64 = roles.iter().map(|(_, weight)| weight).sum();
        let [w, d] = self.surface.size;
        let mut middles: Vec<DVec2> = Vec::new();
        for _ in 0..rng.between(count[0], count[1]) {
            let mut pick = rng.unit() * total;
            let role = roles
                .iter()
                .find(|(_, weight)| {
                    pick -= weight;
                    pick < 0.0
                })
                .or(roles.last())
                .map(|(role, _)| role.as_str());
            let Some((role, family)) =
                role.and_then(|role| kit.get(role).map(|f| (role, f.clone())))
            else {
                continue;
            };
            let (request, look) = Self::request(kit, role, family.as_ref(), &none, None, rng);
            let footprint = family.footprint(&request);
            let found = (0..SCATTER_TRIES).find_map(|_| {
                let middle = DVec2::new(rng.range(-w * 0.5, w * 0.5), rng.range(-d * 0.5, d * 0.5));
                let yaw = rng.range(-PI, PI) * self.mess;
                let pose = centred(footprint, DVec3::new(middle.x, 0.0, middle.y), yaw);
                (middles.iter().all(|m| m.distance(middle) >= spacing)
                    && self.free(footprint, pose, true))
                .then_some((middle, pose))
            });
            if let Some((middle, pose)) = found {
                self.put(role, request, look, footprint, pose);
                middles.push(middle);
            }
        }
    }

    #[allow(clippy::too_many_arguments, reason = "the pile's own five numbers")]
    fn pile(
        &mut self,
        kit: &Kit,
        roles: &[(String, f64)],
        count: [u32; 2],
        layers: u32,
        support: f64,
        gap: [f64; 2],
        rng: &mut SplitMix64,
    ) {
        let mut items = drawn(kit, roles, count, Some(FLAT), rng);
        // Largest first: the bottom layer takes them, and each layer above the next.
        items.sort_by(|a, b| {
            (b.footprint[0] * b.footprint[2]).total_cmp(&(a.footprint[0] * a.footprint[2]))
        });
        let [w, d] = self.surface.size;
        let back = -d * 0.5;
        let mut items = items.into_iter().peekable();
        // The layer below: each thing's plan rectangle and its top.
        let mut below: Vec<([DVec2; 2], f64)> = Vec::new();
        let mut x = -w * 0.5;
        let mut failures = 0;
        while let Some(item) = items.peek() {
            let spacing = if below.is_empty() {
                0.0
            } else {
                gap[0] + (gap[1] - gap[0]) * rng.unit() * self.mess
            };
            let [a, u, _] = item.footprint;
            let start = x + spacing;
            if start + a > w * 0.5 + EPS || failures >= ROW_FAILURES {
                break;
            }
            let pose = Pose::at([start + a * 0.5, 0.0, back]);
            x = start + a;
            if !self.free(item.footprint, pose, true) {
                failures += 1;
                continue;
            }
            let Some(item) = items.next() else { break };
            below.push((rect(item.footprint, pose), u));
            self.put(&item.role, item.request, item.look, item.footprint, pose);
        }
        let mut left: Vec<Drawn> = items.collect();
        for _ in 1..layers {
            let mut layer: Vec<([DVec2; 2], f64)> = Vec::new();
            for pair in below.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                // Centred over the join, resting on the higher of the two.
                let join = f64::midpoint(a.0[1].x, b.0[0].x);
                let height = a.1.max(b.1);
                let found = left.iter().position(|item| {
                    let pose = Pose::at([join, height, back]);
                    let own = rect(item.footprint, pose);
                    let area = (own[1] - own[0]).element_product();
                    let resting: f64 = below
                        .iter()
                        .filter(|(_, top)| (top - height).abs() <= ON_TOP)
                        .map(|(under, _)| overlap(&own, under))
                        .sum();
                    area > 0.0
                        && resting >= support * area - EPS
                        && fits(item.footprint, pose, self.surface)
                        && !layer.iter().any(|(other, _)| overlap(&own, other) > EPS)
                });
                let Some(at) = found else { continue };
                let item = left.remove(at);
                let pose = Pose::at([join, height, back]);
                layer.push((rect(item.footprint, pose), height + item.footprint[1]));
                self.put(&item.role, item.request, item.look, item.footprint, pose);
            }
            if layer.len() < 2 {
                break;
            }
            below = layer;
        }
    }

    fn lean(
        &mut self,
        kit: &Kit,
        roles: &[(String, f64)],
        count: [u32; 2],
        angle: [f64; 2],
        gap: [f64; 2],
        rng: &mut SplitMix64,
    ) {
        let [w, d] = self.surface.size;
        let back = -d * 0.5;
        let mut x = -w * 0.5;
        for item in drawn(kit, roles, count, Some(LEANING), rng) {
            let tilt = rng.range(angle[0], angle[1]);
            let spacing = if self.placed.is_empty() {
                0.0
            } else {
                gap[0] + (gap[1] - gap[0]) * rng.unit()
            };
            let [a, u, _] = item.footprint;
            let start = x + spacing;
            if start + a > w * 0.5 + EPS {
                break;
            }
            x = start + a;
            // Tipped back about its foot's back edge, which stands far enough out that the
            // top's back edge meets the back plane.
            let pose = Pose {
                translation: DVec3::new(start + a * 0.5, 0.0, back + u * tilt.sin()),
                rotation: DQuat::from_rotation_x(-tilt),
            };
            if self.free(item.footprint, pose, true) {
                self.put(&item.role, item.request, item.look, item.footprint, pose);
            }
        }
    }

    fn hang(
        &mut self,
        kit: &Kit,
        roles: &[(String, f64)],
        hooks: &[Pose],
        chance: f64,
        rng: &mut SplitMix64,
    ) {
        let none = BTreeMap::new();
        for hook in hooks {
            // Every hook draws the same whether or not it is used, so a hook added at the end
            // moves no other.
            let used = rng.chance(chance);
            let Some((role, family)) = pick(kit, roles, rng) else {
                continue;
            };
            let (request, look) = Self::request(kit, role, family.as_ref(), &none, Some(HUNG), rng);
            if !used {
                continue;
            }
            let Some(point) = family.hook(&request) else {
                continue;
            };
            let footprint = family.footprint(&request);
            let pose = hook.compose(Pose::at((-DVec3::from_array(point)).to_array()));
            self.put(role, request, look, footprint, pose);
        }
    }

    fn fill(
        &mut self,
        kit: &Kit,
        roles: &[(String, f64)],
        count: [u32; 2],
        heap: bool,
        rng: &mut SplitMix64,
    ) {
        let mut items = drawn(kit, roles, count, None, rng);
        items.sort_by(|a, b| {
            (b.footprint[0] * b.footprint[2]).total_cmp(&(a.footprint[0] * a.footprint[2]))
        });
        let [w, d] = self.surface.size;
        let cell = items
            .iter()
            .map(|item| item.footprint[0].max(item.footprint[2]))
            .fold(0.0, f64::max)
            + FILL_GAP;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a container's width in cells, clamped"
        )]
        let cells = |length: f64| ((length / cell).floor().clamp(1.0, 64.0)) as usize;
        let (columns, rows) = (cells(w), cells(d));
        #[allow(clippy::cast_precision_loss, reason = "a count of cells under 64")]
        let middle = |k: usize, n: usize| (k as f64 - (n as f64 - 1.0) * 0.5) * cell;
        // The cells in an order drawn from the stream, so a few things do not all crowd the
        // back corner.
        let mut order: Vec<(usize, usize)> = (0..rows)
            .flat_map(|r| (0..columns).map(move |c| (c, r)))
            .collect();
        for k in (1..order.len()).rev() {
            let j = usize::try_from(rng.next_u64() % (k as u64 + 1)).unwrap_or(0);
            order.swap(k, j);
        }
        let mut cells_used = order.into_iter();
        let mut bottom: Vec<(DVec2, [DVec2; 4], f64)> = Vec::new();
        let mut left = Vec::new();
        for item in items {
            let [a, u, deep] = item.footprint;
            let slack = ((cell - FILL_GAP - a.max(deep)) * 0.5).max(0.0);
            let jitter = DVec2::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)) * slack * self.mess;
            let yaw = rng.range(-FILL_TURN, FILL_TURN) * self.mess;
            let mut put = false;
            for (c, r) in cells_used.by_ref() {
                let at = DVec2::new(middle(c, columns), middle(r, rows));
                let pose = [(at + jitter, yaw), (at, 0.0)]
                    .into_iter()
                    .map(|(p, turn)| centred(item.footprint, DVec3::new(p.x, 0.0, p.y), turn))
                    .find(|pose| self.free(item.footprint, *pose, true));
                if let Some(pose) = pose {
                    bottom.push((at, plan_quad(item.footprint, pose), u));
                    self.put(
                        &item.role,
                        item.request.clone(),
                        item.look,
                        item.footprint,
                        pose,
                    );
                    put = true;
                    break;
                }
            }
            if !put {
                left.push(item);
            }
        }
        if !heap || left.is_empty() {
            return;
        }
        // The hollows: where two cells side by side, or four, meet.
        let mut hollows: Vec<DVec2> = Vec::new();
        for (k, (a, _, _)) in bottom.iter().enumerate() {
            for (b, _, _) in &bottom[k + 1..] {
                if a.distance(*b) < cell * 1.5 {
                    hollows.push((*a + *b) * 0.5);
                }
            }
        }
        let mut heaped: Vec<[DVec2; 4]> = Vec::new();
        for item in left {
            let found = hollows.iter().enumerate().find_map(|(k, at)| {
                let probe = centred(item.footprint, DVec3::new(at.x, 0.0, at.y), 0.0);
                let quad = plan_quad(item.footprint, probe);
                let under: Vec<f64> = bottom
                    .iter()
                    .filter(|(_, below, _)| quads_overlap(&quad, below))
                    .map(|(_, _, top)| *top)
                    .collect();
                if under.len() < 2 || heaped.iter().any(|other| quads_overlap(&quad, other)) {
                    return None;
                }
                let height = under.iter().copied().fold(0.0, f64::max);
                let pose = centred(item.footprint, DVec3::new(at.x, height, at.y), 0.0);
                fits(item.footprint, pose, self.surface).then_some((k, pose, quad))
            });
            if let Some((k, pose, quad)) = found {
                hollows.remove(k);
                heaped.push(quad);
                self.put(&item.role, item.request, item.look, item.footprint, pose);
            }
        }
    }
}

/// One thing drawn for an arrangement, before it is put down.
struct Drawn {
    role: String,
    request: ThingRequest,
    look: u64,
    footprint: [f64; 3],
}

/// A role by weight, and its family.
fn pick<'r>(
    kit: &Kit,
    roles: &'r [(String, f64)],
    rng: &mut SplitMix64,
) -> Option<(&'r str, std::sync::Arc<dyn Family>)> {
    let total: f64 = roles.iter().map(|(_, weight)| weight).sum();
    let mut pick = rng.unit() * total;
    let role = roles
        .iter()
        .find(|(_, weight)| {
            pick -= weight;
            pick < 0.0
        })
        .or(roles.last())
        .map(|(role, _)| role.as_str())?;
    kit.get(role).map(|family| (role, family.clone()))
}

/// Between `count[0]` and `count[1]` things, each a role by weight asked to rest as `rest`.
fn drawn(
    kit: &Kit,
    roles: &[(String, f64)],
    count: [u32; 2],
    rest: Option<&str>,
    rng: &mut SplitMix64,
) -> Vec<Drawn> {
    let none = BTreeMap::new();
    (0..rng.between(count[0], count[1]))
        .filter_map(|_| {
            let (role, family) = pick(kit, roles, rng)?;
            let (request, look) = Packing::request(kit, role, family.as_ref(), &none, rest, rng);
            let footprint = family.footprint(&request);
            Some(Drawn {
                role: role.to_owned(),
                request,
                look,
                footprint,
            })
        })
        .collect()
}

/// The plan rectangle `[min, max]` of an unturned footprint at `pose`.
fn rect(footprint: [f64; 3], pose: Pose) -> [DVec2; 2] {
    let quad = plan_quad(footprint, pose);
    let (lo, hi) = quad.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    [lo, hi]
}

/// The area two rectangles share.
fn overlap(a: &[DVec2; 2], b: &[DVec2; 2]) -> f64 {
    let lo = a[0].max(b[0]);
    let hi = a[1].min(b[1]);
    let size = (hi - lo).max(DVec2::ZERO);
    size.x * size.y
}
