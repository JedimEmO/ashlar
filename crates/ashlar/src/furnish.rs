//! What furnishing a room means: the kinds of room, the furniture a
//! catalogue offers and how each piece stands, and what a furnishing hands
//! back.
//!
//! This module is the vocabulary and nothing else. It holds plain data and
//! two pure functions, [`hub`] and [`lamp_point`]; the placer that reads a
//! generated building's rooms and fills them is
//! [`layout::furnish_rooms`](crate::layout), and the parts themselves come
//! from a [`Catalogue`] the caller writes. A game that lights its rooms needs
//! [`lamp_point`] alone, which is why it lives down here with no kernel and
//! no generator behind it.
//!
//! ```
//! use ashlar::furnish::{RoomKind, hub};
//! assert_eq!(RoomKind::from_id("s1-bed-2"), RoomKind::Bedroom);
//! // The middle of a rectangle.
//! let middle = hub(&[[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [0.0, 3.0]]);
//! assert!((middle[0] - 2.0).abs() < 1e-9 && (middle[1] - 1.5).abs() < 1e-9);
//! ```

use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

use crate::footprint::ring_contains;
use crate::{Instance, Part, Pose, Room, ValidationError, name, require};

/// How far a pendant's origin, and the room's light, hang below the ceiling.
pub const LAMP_DROP: f64 = 0.55;

/// Spacing of the grid [`hub`] searches.
const HUB_GRID: f64 = 0.10;

/// The most of one item a room may take.
const MAX_COUNT: u32 = 8;

/// What a room is for. Furnishing and finishes vary by it.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[non_exhaustive]
pub enum RoomKind {
    /// The room the street door opens into.
    Hall,
    /// A sitting room with a hearth.
    Living,
    /// A kitchen with a range.
    Kitchen,
    /// A bedroom with a bed.
    Bedroom,
    /// A bathroom or a water closet.
    Bath,
    /// A store room.
    Store,
    /// A study with a desk.
    Study,
    /// The stair core: a pendant and nothing else.
    Stair,
    /// Anything else.
    #[default]
    Other,
}

impl RoomKind {
    /// From a request or room id: `hall`→Hall, `living`→Living,
    /// `kitchen`→Kitchen, `bed`→Bedroom, `bath` or `wc`→Bath, `store`→Store,
    /// `study`→Study, `stair`→Stair, anything else Other. A storey prefix
    /// `s{n}-` and a number suffix `-{n}` are ignored, so `s1-bed-2` is a
    /// bedroom.
    #[must_use]
    pub fn from_id(id: &str) -> Self {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let mut stem = id;
        if let Some((prefix, rest)) = stem.split_once('-')
            && prefix.len() > 1
            && prefix.starts_with('s')
            && digits(&prefix[1..])
        {
            stem = rest;
        }
        if let Some((head, number)) = stem.rsplit_once('-')
            && digits(number)
        {
            stem = head;
        }
        match stem {
            "hall" => Self::Hall,
            "living" => Self::Living,
            "kitchen" => Self::Kitchen,
            "bed" => Self::Bedroom,
            "bath" | "wc" => Self::Bath,
            "store" => Self::Store,
            "study" => Self::Study,
            "stair" => Self::Stair,
            _ => Self::Other,
        }
    }
}

/// How an item stands in a room.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Mount {
    /// Back to a wall, square to it.
    Wall,
    /// Back and one side to the two walls of a right-angled corner (±1°).
    Corner,
    /// At the room's hub, along the longer side of the room's bounding box.
    Centre,
    /// On the top of a placed item with this catalogue id, at its height.
    OnTop(String),
    /// Hung from the ceiling at the hub, its origin [`LAMP_DROP`] below it.
    Ceiling,
}

/// One kind of furniture a catalogue offers.
///
/// The part's origin is the middle of the back edge of its footprint at
/// floor level, and its front faces `+Z`, so a wall item is placed with its
/// origin on the wall and turned to face the room.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent placing rules, each a yes or no a catalogue author sets"
)]
pub struct FurnitureItem {
    /// Unique within its catalogue.
    pub id: String,
    /// `[across, up, deep]` of its footprint box in metres.
    pub size: [f64; 3],
    /// How it stands.
    pub mount: Mount,
    /// Free floor kept in front of it, metres (a bed's side, a hearth's apron).
    pub clearance: f64,
    /// Rooms it goes in; empty is every kind but Stair.
    pub kinds: Vec<RoomKind>,
    /// Fewest and most in one room; the fewest only where it fits.
    pub count: [u32; 2],
    /// A room of a listed kind with `min_area` or more that cannot take it is
    /// reported.
    pub required: bool,
    /// Square metres of floor a room needs before this is tried.
    pub min_area: f64,
    /// Kept off windows: never within 0.5 m in front of a window's span.
    pub tall: bool,
    /// Lies on the floor (a rug): other items may stand on it; kept off door
    /// swings.
    pub flat: bool,
    /// Its height is the room's clear height less 0.02 m (a hearth breast).
    pub to_ceiling: bool,
    /// Relative chance among optional items of one room.
    pub weight: f64,
}

impl FurnitureItem {
    /// An item with this id, size and mount, in every room but a stair, one
    /// at most, optional, with no clearance, at weight one.
    #[must_use]
    pub fn new(id: impl Into<String>, size: [f64; 3], mount: Mount) -> Self {
        Self {
            id: id.into(),
            size,
            mount,
            clearance: 0.0,
            kinds: Vec::new(),
            count: [0, 1],
            required: false,
            min_area: 0.0,
            tall: false,
            flat: false,
            to_ceiling: false,
            weight: 1.0,
        }
    }

    /// Whether it may go in a room of `kind`.
    #[must_use]
    pub fn goes_in(&self, kind: RoomKind) -> bool {
        if self.kinds.is_empty() {
            kind != RoomKind::Stair
        } else {
            self.kinds.contains(&kind)
        }
    }

    /// Check the item's numbers, each at its own path: a name at
    /// `{path}.id`, finite positive sizes at `{path}.size`,
    /// `count[0] <= count[1] <= 8` at `{path}.count`, a finite clearance and
    /// floor area of zero or more at `{path}.clearance` and `{path}.min_area`,
    /// a finite weight of zero or more at `{path}.weight`, and the host of an
    /// [`Mount::OnTop`] named at `{path}.mount`.
    ///
    /// # Errors
    ///
    /// The first number out of its range.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        name(&self.id, &format!("{path}.id"))?;
        require(
            self.size.iter().all(|v| v.is_finite() && *v > 0.0),
            &format!("{path}.size"),
            &format!(
                "a furniture size is finite and positive, not {:?}",
                self.size
            ),
        )?;
        let [fewest, most] = self.count;
        require(
            fewest <= most && most <= MAX_COUNT,
            &format!("{path}.count"),
            &format!(
                "a room takes between count[0] and count[1] of an item, at most {MAX_COUNT}, not \
                 [{fewest}, {most}]"
            ),
        )?;
        require(
            self.clearance.is_finite() && self.clearance >= 0.0,
            &format!("{path}.clearance"),
            &format!(
                "clearance is finite and zero or more, not {}",
                self.clearance
            ),
        )?;
        require(
            self.min_area.is_finite() && self.min_area >= 0.0,
            &format!("{path}.min_area"),
            &format!("min_area is finite and zero or more, not {}", self.min_area),
        )?;
        require(
            self.weight.is_finite() && self.weight >= 0.0,
            &format!("{path}.weight"),
            &format!("weight is finite and zero or more, not {}", self.weight),
        )?;
        if let Mount::OnTop(host) = &self.mount {
            name(host, &format!("{path}.mount"))?;
        }
        Ok(())
    }
}

/// The parts a furnishing places, built per room so each part's elements
/// carry that room's zone (the culler hides furniture with its room).
pub trait Catalogue {
    /// Every item it offers, in the order a furnishing tries them.
    fn items(&self) -> &[FurnitureItem];

    /// The part for `item`, with id `part_id`, every element zoned to
    /// `room.id`, interior and `to_ceiling` sized to `room.height`.
    ///
    /// # Errors
    ///
    /// When the item is not the catalogue's or its part does not validate.
    fn part(&self, item: &str, part_id: &str, room: &FurnishRoom) -> Result<Part, ValidationError>;
}

/// One room as furnishing sees it, in the building frame.
#[derive(Clone, Debug, PartialEq)]
pub struct FurnishRoom {
    /// The room's id, as its [`Room`] has it.
    pub id: String,
    /// What it is for.
    pub kind: RoomKind,
    /// The merge group its storey's instances go in (`s0`, `s1`, ...).
    pub group: Option<String>,
    /// The room line (wall faces), counter-clockwise, `[x, z]`.
    pub ring: Vec<[f64; 2]>,
    /// Finished floor height, metres.
    pub floor: f64,
    /// Clear height, metres.
    pub height: f64,
    /// Its doors and windows.
    pub openings: Vec<RoomOpening>,
}

/// A door or window on a room's boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomOpening {
    /// A door rather than a window.
    pub door: bool,
    /// Centre on the room line, `[x, z]`.
    pub at: [f64; 2],
    /// Clear width.
    pub width: f64,
    /// Unit normal into the room.
    pub inward: [f64; 2],
    /// Above the floor: 0 for a door.
    pub sill: f64,
    /// Above the floor: the top of the opening.
    pub head: f64,
    /// The hinge on the room line when a leaf swings into this room.
    pub swing: Option<[f64; 2]>,
}

/// One placed item.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// The catalogue item.
    pub item: String,
    /// The room it stands in.
    pub room: String,
    /// The instance that places it.
    pub instance: String,
    /// The part that instance places.
    pub part: String,
    /// Where its origin stands and how it is turned, building frame.
    pub pose: Pose,
    /// Its footprint's corners on the floor, building frame.
    pub footprint: [[f64; 2]; 4],
}

/// What one room was given, and what it kept clear.
#[derive(Clone, Debug, PartialEq)]
pub struct FurnishedRoom {
    /// The room's id.
    pub id: String,
    /// What stands in it.
    pub placed: Vec<Placed>,
    /// Door swings, door approaches and corridor bands, as quads.
    pub keep_out: Vec<[[f64; 2]; 4]>,
    /// For each door: 0.9 m in from the room line on its inward normal, at
    /// floor height. Always free floor; the walk test's waypoints.
    pub approach: Vec<[f64; 3]>,
    /// Required items it could not take.
    pub missing: Vec<String>,
}

/// A furnishing: the rooms, and the parts and instances to add.
#[derive(Clone, Debug, Default)]
pub struct Furnished {
    /// Each room furnished, in the order given.
    pub rooms: Vec<FurnishedRoom>,
    /// One part per placed item.
    pub parts: Vec<Part>,
    /// One instance per placed item.
    pub instances: Vec<Instance>,
}

/// Distance from `p` to the nearest edge of `ring`.
fn edge_distance(ring: &[DVec2], point: DVec2) -> f64 {
    (0..ring.len())
        .map(|index| {
            let (from, to) = (ring[index], ring[(index + 1) % ring.len()]);
            let along = to - from;
            let t = if along.length_squared() > 0.0 {
                ((point - from).dot(along) / along.length_squared()).clamp(0.0, 1.0)
            } else {
                0.0
            };
            point.distance(from + along * t)
        })
        .fold(f64::INFINITY, f64::min)
}

/// The area centroid of a ring, or its first vertex when it has no area.
fn centroid(ring: &[DVec2]) -> DVec2 {
    let n = ring.len();
    let (mut area, mut sum) = (0.0, DVec2::ZERO);
    for k in 0..n {
        let (a, b) = (ring[k], ring[(k + 1) % n]);
        let cross = a.perp_dot(b);
        area += cross;
        sum += (a + b) * cross;
    }
    if area.abs() < 1e-12 {
        ring.first().copied().unwrap_or(DVec2::ZERO)
    } else {
        sum / (3.0 * area)
    }
}

/// The point of a ring farthest from its edges, inside it.
///
/// Searched on a 0.10 m grid laid through the middle of the ring's bounds,
/// with the ring's centroid tried too when it is inside. Of points equally
/// far from the edges, the one nearest the centroid wins, then the lowest
/// `x`, then the lowest `z`. So it is the middle of a rectangle, a point on
/// the spine of an L's fatter arm, and never farther from the edges than
/// the centroid. A ring too thin for the grid is searched again at a tenth
/// of the spacing; one with fewer than three points has its first point, or
/// the origin.
#[must_use]
pub fn hub(ring: &[[f64; 2]]) -> [f64; 2] {
    let ring: Vec<DVec2> = ring.iter().copied().map(DVec2::from_array).collect();
    if ring.len() < 3 {
        return ring.first().map_or([0.0; 2], DVec2::to_array);
    }
    let (lo, hi) = ring.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    let middle = (lo + hi) * 0.5;
    let centre = centroid(&ring);
    let mut best: Option<(f64, f64, DVec2)> = None;
    let consider = |best: &mut Option<(f64, f64, DVec2)>, p: DVec2| {
        if !ring_contains(&ring, p) {
            return;
        }
        let far = edge_distance(&ring, p);
        let near = p.distance(centre);
        let better = best.is_none_or(|(b_far, b_near, b)| {
            if (far - b_far).abs() > 1e-9 {
                far > b_far
            } else if (near - b_near).abs() > 1e-9 {
                near < b_near
            } else {
                (p.x, p.y) < (b.x, b.y)
            }
        });
        if better {
            *best = Some((far, near, p));
        }
    };
    consider(&mut best, centre);
    let mut step = HUB_GRID;
    for _ in 0..3 {
        let reach = ((hi - lo) * 0.5 / step).ceil();
        // A finer grid over a large ring would run for ever; past a million
        // points the ring keeps what it found, or its first point.
        if (2.0 * reach.x + 1.0) * (2.0 * reach.y + 1.0) > 1.0e6 {
            break;
        }
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a count of grid steps under a thousand, checked above"
        )]
        let (nx, nz) = (reach.x as i32, reach.y as i32);
        for i in -nx..=nx {
            for j in -nz..=nz {
                consider(
                    &mut best,
                    middle + DVec2::new(f64::from(i), f64::from(j)) * step,
                );
            }
        }
        if best.is_some() {
            break;
        }
        step *= 0.1;
    }
    best.map_or(ring[0].to_array(), |(_, _, p)| p.to_array())
}

/// Where a room's lamp hangs, building frame: the [`hub`] of its outline (or
/// the middle of its box), `size[1] - LAMP_DROP` above its floor.
#[must_use]
pub fn lamp_point(room: &Room) -> DVec3 {
    let [x, z] = if room.outline.len() >= 3 {
        hub(&room.outline)
    } else {
        [room.size[0] * 0.5, room.size[2] * 0.5]
    };
    room.pose
        .transform_point(DVec3::new(x, room.size[1] - LAMP_DROP, z))
}
