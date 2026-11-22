//! Generated buildings from a lot and a program.
//!
//! [`generate`] turns a [`LotSpec`] (a footprint, a storey count, the rooms each storey wants
//! and a roof) into an ordinary validated [`Building`]: a [`Floorplan`] of polygon rooms, a
//! stair core stacked through every storey, doors on a spanning tree from the street door,
//! windows where the facade grammar puts its bays, a plinth and string courses, and a
//! [`FootprintRoof`](crate::roof::FootprintRoof) over it all. Nothing new reaches the recipe;
//! the building is what an author could have written by hand.
//!
//! ```
//! use ashlar::layout::{generate, seeded_spec};
//!
//! let generated = generate(&seeded_spec(7))?;
//! assert!(!generated.building.rooms().is_empty());
//! # Ok::<(), ashlar::ValidationError>(())
//! ```
//!
//! The building comes back in its principal frame: the footprint turned so its longest edge
//! lies along an axis, with its bounds starting at the origin. Partitions run along `x` and `z`
//! in that frame, so they meet at right angles however the lot is turned, and
//! [`GeneratedBuilding::frame`] puts the building back on its lot.
//!
//! What it does not do, in this pass: holes in a footprint (a courtyard) are refused, every
//! storey shares the footprint, there is one U-switchback core, and a requested adjacency is a
//! wish, kept where two rooms share a wall long enough for a door and reported otherwise. Room
//! areas follow the weights roughly: a cut snaps to 5 cm, keeps clear of corners and the street
//! door, and may be abandoned, in which case the requests share one room.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "storey and room counts are small integers, and band heights over a storey height are positive"
)]
#![allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "the solver's steps read in order, and plan geometry reads best in its own letters"
)]

mod core;
mod dress;
mod fit;
mod furnish;
mod graph;
mod houses;
mod lots;
mod openings;
mod partition;

use std::collections::{BTreeMap, BTreeSet};

use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

pub(crate) use self::furnish::face_ring;
pub use self::furnish::{furnish_rooms, rooms_of, with_furniture};
pub use self::graph::{LinkKind, RoomEnd, RoomGraph, RoomLink, room_graph};
pub use self::houses::{HouseSize, cottage_facade, seeded_house};
pub use self::lots::{LotFamily, seeded_lot, seeded_spec};

use self::core::{Core, CoreShape};
use self::lots::SplitMix64;
use self::openings::{Doors, PlanRoom};
use self::partition::{Context, Grid, rect_ring};
use crate::facade::{
    EdgeRows, FacadeEdge, FacadeGrammar, Module, ModuleWidth, Row, Term, Tier, TierCount,
};
use crate::floorplan::{
    Cutout, DoorLeaf, DoorSpec, Floorplan, LeafStyle, RoomSpec, StoreyPlan, WindowDress,
    WindowSpec, wall_runs,
};
use crate::footprint::{Footprint, ring_area};
use crate::furnish::RoomKind;
use crate::roof::RoofSpec;
use crate::{Building, Instance, MergeGroup, Pose, ValidationError};

/// Exterior wall thickness: `Floorplan`'s default, and the roof's gable walls.
const EXTERIOR: f64 = 0.28;
/// Partition thickness: `Floorplan`'s default.
const PARTITION: f64 = 0.14;
/// Floor slab thickness.
const SLAB: f64 = 0.2;
/// Most a window moves along its bay before it is dropped, in steps of this.
const SLIDE_STEP: f64 = 0.10;
/// How many slide steps are tried each way.
const SLIDE_STEPS: u32 = 4;
/// What a slid window keeps from its bay's edge, past its own half width.
const SLIDE_MARGIN: f64 = 0.05;
/// Least wall between two windows' jambs on one storey.
const WINDOW_GAP: f64 = 0.5;
/// Most retries of a plan whose dress a wall refused.
const DRESS_RETRIES: usize = 400;
/// Most pieces a storey's room line is shared out over.
const MAX_PIECES: usize = 4;
/// Most rooms a storey asks for.
const MAX_ROOMS: usize = 32;
/// Most assignments of requests to pieces tried one by one: four pieces and nine rooms.
const EXHAUSTIVE: usize = 1 << 18;

/// One room a storey asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomRequest {
    /// Unique within its storey; the room is `s{storey}-{id}` in the building.
    pub id: String,
    /// Relative area within its storey.
    pub weight: f64,
    /// The room the street door opens into. Exactly one, on the ground storey.
    #[serde(default)]
    pub entrance: bool,
    /// What the room is for; [`RoomKind::from_id`] of `id` when `None`.
    #[serde(default)]
    pub kind: Option<RoomKind>,
}

impl RoomRequest {
    /// A request with this id and weight, not the entrance, its kind read from the id.
    #[must_use]
    pub fn new(id: impl Into<String>, weight: f64) -> Self {
        Self {
            id: id.into(),
            weight,
            entrance: false,
            kind: None,
        }
    }

    /// The same request, as the room the street door opens into.
    #[must_use]
    pub fn entrance(mut self) -> Self {
        self.entrance = true;
        self
    }

    /// What the room is for: its own kind, or the one its id names.
    #[must_use]
    pub fn room_kind(&self) -> RoomKind {
        self.kind.unwrap_or_else(|| RoomKind::from_id(&self.id))
    }
}

/// The sizes of a generated building's openings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OpeningSizes {
    /// The street door, `[width, height]`.
    pub entrance: [f64; 2],
    /// A door between two rooms, `[width, height]`.
    pub door: [f64; 2],
    /// A window, `[width, height, sill]`.
    pub window: [f64; 3],
}

impl Default for OpeningSizes {
    fn default() -> Self {
        Self {
            entrance: [1.2, 2.3],
            door: [openings::DOOR_WIDTH, 2.1],
            window: [openings::WINDOW_WIDTH, 1.4, 0.9],
        }
    }
}

/// [`WindowDress`] as RON writes it.
#[derive(Serialize, Deserialize)]
#[serde(remote = "WindowDress", default, deny_unknown_fields)]
struct WindowDressDef {
    bars: [u32; 2],
    shutters: bool,
    stool: bool,
    curtains: bool,
}

impl Default for WindowDressDef {
    fn default() -> Self {
        let WindowDress {
            bars,
            shutters,
            stool,
            curtains,
        } = WindowDress::default();
        Self {
            bars,
            shutters,
            stool,
            curtains,
        }
    }
}

/// [`LeafStyle`] as RON writes it.
#[derive(Serialize, Deserialize)]
#[serde(remote = "LeafStyle")]
enum LeafStyleDef {
    Boarded,
    Panelled,
}

/// What a generated house wears besides its walls: door leaves, window dress, the
/// finishes of its rooms, shutters on bays with no window, a doorstep.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent pieces of dress, each one a lot asks for or not"
)]
pub struct HouseDress {
    /// A leaf on the street door and on every door between two rooms. Doors into the
    /// stair core stay open doorways.
    pub leaves: bool,
    /// How the street door's leaf is made.
    #[serde(with = "LeafStyleDef")]
    pub street_leaf: LeafStyle,
    /// How the leaves between rooms are made.
    #[serde(with = "LeafStyleDef")]
    pub inner_leaf: LeafStyle,
    /// Radians the inner leaves stand open at when spawned; a door into a bath stays shut.
    pub inner_open: f64,
    /// Bars, stools and shutters on every window; curtains only in a living room, a
    /// bedroom or a study.
    #[serde(with = "WindowDressDef")]
    pub window: WindowDress,
    /// Give every pane a far twin in slot `glass_far` for the levels that drop the rooms.
    pub far_glass: bool,
    /// Dress a bay that takes no window with closed shutters and a sill on the facade.
    pub blind_bays: bool,
    /// A 1.6 x 0.6 m threshold stone in front of the street door, 2 cm proud of the floor.
    pub doorstep: bool,
    /// The slots each kind of room may wear.
    pub finishes: Finishes,
}

impl Default for HouseDress {
    fn default() -> Self {
        Self {
            leaves: false,
            street_leaf: LeafStyle::Boarded,
            inner_leaf: LeafStyle::Panelled,
            inner_open: 1.45,
            window: WindowDress::default(),
            far_glass: false,
            blind_bays: false,
            doorstep: false,
            finishes: Finishes::default(),
        }
    }
}

/// The slots a room's surfaces may wear, by the kind of room. The lot binds the materials.
///
/// A list with nothing for a room's kind leaves that surface in the plain slot
/// (`plaster`, `floor`, `ceiling`, or the plan's trim).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Finishes {
    /// Wall faces.
    pub walls: Vec<Finish>,
    /// Floors.
    pub floors: Vec<Finish>,
    /// Ceilings.
    pub ceilings: Vec<Finish>,
    /// Baseboards, cornices, casings and stools.
    pub trims: Vec<Finish>,
}

/// One slot a surface may wear, the rooms it goes in, and how often it is chosen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finish {
    /// The slot.
    pub slot: String,
    /// The kinds of room it goes in; empty is every kind.
    #[serde(default)]
    pub kinds: Vec<RoomKind>,
    /// Relative chance among the finishes a room may wear.
    pub weight: f64,
}

impl Finish {
    /// `slot` in rooms of `kinds` (every kind when empty) at `weight`.
    #[must_use]
    pub fn new(slot: impl Into<String>, kinds: &[RoomKind], weight: f64) -> Self {
        Self {
            slot: slot.into(),
            kinds: kinds.to_vec(),
            weight,
        }
    }

    /// Whether a room of `kind` may wear it.
    #[must_use]
    pub fn fits(&self, kind: RoomKind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }
}

/// The rooms one storey asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreyProgram {
    /// One to 32.
    pub rooms: Vec<RoomRequest>,
}

/// A lot and what to build on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LotSpec {
    /// The building's id, and the prefix of its parts.
    pub id: String,
    /// The outer face of the exterior walls, in the lot's frame. No holes in this pass.
    pub footprint: Footprint,
    /// Outer-ring edge the entrance is on; the longest edge when `None`.
    #[serde(default)]
    pub street_edge: Option<u32>,
    /// Floor to floor, 2.9 to 4.0 m; the slab is 0.2 m, so the clear height is this less 0.2.
    pub storey_height: f64,
    /// Ground first; 1 to 4 storeys.
    pub storeys: Vec<StoreyProgram>,
    /// Pairs of room ids a door should join where they touch.
    #[serde(default)]
    pub adjacent: Vec<[String; 2]>,
    /// The roof asked for.
    pub roof: RoofSpec,
    /// The facade; [`default_facade`] when `None`.
    #[serde(default)]
    pub facade: Option<FacadeGrammar>,
    /// Slot to material key, passed to the building; a slot left out gets a library material.
    #[serde(default)]
    pub materials: BTreeMap<String, String>,
    /// Seeds every choice the solver makes between equals.
    pub seed: u64,
    /// The sizes of the street door, the doors between rooms and the windows.
    #[serde(default)]
    pub openings: OpeningSizes,
    /// Leaves, window dress, finishes, blind bays and a doorstep; `None` builds none of them.
    #[serde(default)]
    pub dress: Option<HouseDress>,
}

/// The slots a generated building names.
pub const SLOTS: [&str; 13] = [
    "facade",
    "reveal",
    "structure",
    "trim",
    "sill",
    "glass",
    "plaster",
    "floor",
    "ceiling",
    "roof",
    "metal",
    "dressing",
    "stair",
];

/// What a slot is bound to when [`LotSpec::materials`] leaves it out.
fn default_material(slot: &str) -> &'static str {
    match slot {
        "structure" | "sill" => "library:formed-concrete",
        "trim" => "library:painted-boards",
        "glass" => "library:glass",
        "floor" | "stair" => "library:wood-floor",
        "roof" => "library:clay-roof-tiles",
        "metal" => "library:steel",
        "dressing" => "library:ashlar-blocks",
        _ => "library:plaster",
    }
}

/// The slots a dressed building adds, and what each is bound to when the lot leaves it out.
const DRESS_SLOTS: [(&str, &str); 5] = [
    ("glass", "library:window-glass"),
    ("glass_far", "library:glass"),
    ("door", "library:painted-boards"),
    ("shutter", "library:painted-boards"),
    ("curtain", "library:woven-banner"),
];

/// What a finish slot is bound to when the lot leaves it out.
fn finish_default(surface: usize) -> &'static str {
    match surface {
        1 => "library:wood-floor",
        3 => "library:painted-boards",
        _ => "library:plaster",
    }
}

/// The facade a [`LotSpec`] without one gets.
///
/// Corners take up the slack, bays are 2.7 m with a window in each, and the street edge's
/// ground band centres a 3.4 m entrance between them. An edge too short for two corners is a
/// blank pier. [`generate`] adds the street edge's rows; the grammar does not know which edge
/// that is.
pub fn default_facade(storey_height: f64) -> FacadeGrammar {
    let one = |m: &str| Term::One(m.into());
    let bays = || Term::Repeat {
        module: "bay".into(),
        min: 0,
        max: None,
    };
    FacadeGrammar {
        modules: vec![
            Module {
                id: "corner".into(),
                width: ModuleWidth::Stretch {
                    min: 0.5,
                    max: None,
                },
            },
            Module {
                id: "bay".into(),
                width: ModuleWidth::Fixed(2.7),
            },
            Module {
                id: "entrance".into(),
                width: ModuleWidth::Fixed(3.4),
            },
            Module {
                id: "pier".into(),
                width: ModuleWidth::Stretch {
                    min: 0.0,
                    max: None,
                },
            },
        ],
        rows: vec![
            Row {
                id: "street".into(),
                terms: vec![
                    one("corner"),
                    bays(),
                    one("entrance"),
                    bays(),
                    one("corner"),
                ],
                symmetric: true,
            },
            Row {
                id: "plain".into(),
                terms: vec![one("corner"), bays(), one("corner")],
                symmetric: true,
            },
            Row {
                id: "blank".into(),
                terms: vec![one("pier")],
                symmetric: false,
            },
        ],
        tiers: vec![
            Tier {
                id: "ground".into(),
                height: storey_height,
                count: TierCount::Once,
                rows: EdgeRows {
                    default: vec!["plain".into(), "blank".into()],
                    by_edge: BTreeMap::new(),
                },
            },
            Tier {
                id: "upper".into(),
                height: storey_height,
                count: TierCount::Fill,
                rows: EdgeRows {
                    default: vec!["plain".into(), "blank".into()],
                    by_edge: BTreeMap::new(),
                },
            },
        ],
    }
}

/// A stair as the room graph sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct StairLink {
    /// The stair's instance.
    pub instance: String,
    /// The room it starts in.
    pub lower: String,
    /// The room it arrives in, one storey up.
    pub upper: String,
    /// Building-frame point 0.3 m in front of the first riser, 0.05 m above the lower floor.
    pub foot: DVec3,
    /// Building-frame point 0.3 m past the last nosing, 0.05 m above the upper floor.
    pub head: DVec3,
    /// Building-frame point in the middle of the half landing, 0.05 m above it.
    pub landing: DVec3,
}

/// A door or window the solver placed.
#[derive(Clone, Debug, PartialEq)]
pub struct DoorOutcome {
    /// The opening's id, and its portal's.
    pub id: String,
    /// The storey it is on.
    pub storey: u32,
    /// The rooms either side; the second is `None` for the street door and a window.
    pub rooms: [Option<String>; 2],
    /// Its centre in the building frame, on the wall's room line.
    pub at: [f64; 2],
    /// Clear width.
    pub width: f64,
    /// Clear height.
    pub height: f64,
    /// Sill above the storey's floor; 0 for a door.
    pub sill: f64,
    /// Unit normal on the room line pointing into `rooms[0]`.
    pub normal: [f64; 2],
    /// The leaf hung in it, for a door that has one.
    pub leaf: Option<LeafOutcome>,
}

/// A door leaf as the built plan hung it.
#[derive(Clone, Debug, PartialEq)]
pub struct LeafOutcome {
    /// The hinge on the room line, building frame: on the wall face for an exterior door,
    /// on the partition's middle line for a door between rooms.
    pub hinge: [f64; 2],
    /// The room it swings into.
    pub into: String,
    /// Open limit, radians.
    pub open: f64,
    /// Where a spawned building stands it, radians.
    pub initial: f64,
}

/// A room the solver made, and how near it came to what was asked.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomOutcome {
    /// The room's id in the building.
    pub id: String,
    /// The storey it is on.
    pub storey: u32,
    /// Its floor, in square metres, measured on the room line.
    pub area: f64,
    /// What its requests' weights asked for. The stair core asks for its own area.
    pub target_area: f64,
    /// The request ids it holds when it holds more than one; empty otherwise.
    pub merged_from: Vec<String>,
    /// What it is for: its first request's kind, or `Stair` for the core.
    pub kind: RoomKind,
    /// The room line, building frame, counter-clockwise: wall faces on the exterior and
    /// partitions' middle lines inside, as the plan was given it.
    pub ring: Vec<[f64; 2]>,
    /// Finished floor height.
    pub floor: f64,
    /// Clear height.
    pub height: f64,
    /// The slots its surfaces wear: `[wall, floor, ceiling, trim]`.
    pub slots: [String; 4],
}

/// Everything the solver decided that a caller may want to check.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutReport {
    /// Every room, storey by storey.
    pub rooms: Vec<RoomOutcome>,
    /// Every door, street door first.
    pub doors: Vec<DoorOutcome>,
    /// Every window, storey by storey.
    pub windows: Vec<DoorOutcome>,
    /// The stairs, from the ground up.
    pub stair_links: Vec<StairLink>,
    /// Windows the facade asked for that no wall could take.
    pub dropped_windows: Vec<String>,
    /// Requested adjacencies with no wall long enough for a door.
    pub unmet_adjacency: Vec<[String; 2]>,
    /// Why the roof asked for was not built, if it fell back to a hip.
    pub roof_fallback: Option<String>,
    /// Bays dressed with closed shutters because no window fitted them.
    pub blind_bays: Vec<String>,
    /// Windows moved along their bay off its centre, and how far, in metres (signed along
    /// the edge).
    pub slid_windows: Vec<(String, f64)>,
}

/// A generated building.
#[derive(Clone, Debug)]
pub struct GeneratedBuilding {
    /// In the building's principal frame: the longest edge along an axis, bounds starting at the origin.
    pub building: Building,
    /// Places the building in the lot's frame: `lot = frame · building`.
    pub frame: Pose,
    /// What the solver decided.
    pub report: LayoutReport,
    /// The plan the building was compiled from, in the building's frame, with the dress
    /// that fitted.
    pub plan: Floorplan,
}

fn refuse(path: impl Into<String>, reason: impl Into<String>) -> ValidationError {
    ValidationError {
        path: path.into(),
        reason: reason.into(),
    }
}

fn under_lot(error: ValidationError) -> ValidationError {
    refuse(format!("lot.{}", error.path), error.reason)
}

/// Snap coordinates that agree to within a micrometre to one value, so an edge meant to lie
/// along an axis does after a turn.
fn snap_coordinates(ring: &[DVec2]) -> Vec<DVec2> {
    let mut out = ring.to_vec();
    for axis in 0..2 {
        let mut order: Vec<usize> = (0..ring.len()).collect();
        order.sort_by(|&a, &b| ring[a][axis].total_cmp(&ring[b][axis]));
        let mut anchor = f64::NAN;
        for i in order {
            let v = ring[i][axis];
            if (v - anchor).abs() > 1e-6 || anchor.is_nan() {
                anchor = v;
            }
            out[i][axis] = anchor;
        }
    }
    out
}

/// Check what a spec asks for before anything is built.
fn validate(spec: &LotSpec) -> Result<(), ValidationError> {
    if !spec.footprint.holes().is_empty() {
        return Err(refuse(
            "lot.footprint",
            "a footprint with holes (a courtyard) is not generated in this pass",
        ));
    }
    let outer = spec.footprint.outer();
    for (i, corner) in outer.iter().enumerate() {
        let angle = spec.footprint.interior_angle(0, i as u32).to_degrees();
        if (angle - 180.0).abs() > 1e-6 && !(60.0 - 1e-9..=300.0 + 1e-9).contains(&angle) {
            return Err(refuse(
                "lot.footprint",
                format!(
                    "the corner at [{:.3}, {:.3}] is {angle:.1} degrees; exterior walls meet at 60 \
                     to 300 degrees",
                    corner.x, corner.y
                ),
            ));
        }
    }
    if !(spec.storey_height.is_finite() && (2.9..=4.0).contains(&spec.storey_height)) {
        return Err(refuse(
            "lot.storey_height",
            format!("storey height {} m is not 2.9 to 4.0 m", spec.storey_height),
        ));
    }
    if !(1..=4).contains(&spec.storeys.len()) {
        return Err(refuse(
            "lot.storeys",
            format!("{} storeys; a lot has 1 to 4", spec.storeys.len()),
        ));
    }
    if let Some(edge) = spec.street_edge
        && edge as usize >= outer.len()
    {
        return Err(refuse(
            "lot.street_edge",
            format!("edge {edge} of a footprint with {} edges", outer.len()),
        ));
    }
    let mut entrances = 0;
    for (s, storey) in spec.storeys.iter().enumerate() {
        let path = format!("lot.storeys[{s}]");
        if storey.rooms.is_empty() {
            return Err(refuse(path, "a storey asks for no rooms"));
        }
        if storey.rooms.len() > MAX_ROOMS {
            return Err(refuse(
                path,
                format!(
                    "{} rooms; a storey has at most {MAX_ROOMS}",
                    storey.rooms.len()
                ),
            ));
        }
        let mut seen = BTreeSet::new();
        for room in &storey.rooms {
            let room_path = format!("{path}.rooms[{}]", room.id);
            let named = !room.id.is_empty()
                && room
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !named || !seen.insert(room.id.as_str()) {
                return Err(refuse(
                    room_path,
                    "a room id is unique in its storey and made of letters, digits, '-' and '_'",
                ));
            }
            if !(room.weight.is_finite() && room.weight > 0.0) {
                return Err(refuse(room_path, "a room's weight is finite and positive"));
            }
            if room.entrance {
                if s != 0 {
                    return Err(refuse(room_path, "the entrance is on the ground storey"));
                }
                entrances += 1;
            }
        }
    }
    if entrances != 1 {
        return Err(refuse(
            "lot.storeys",
            format!("the ground storey has {entrances} entrance rooms; it needs exactly one"),
        ));
    }
    let clear = spec.storey_height - SLAB;
    let OpeningSizes {
        entrance,
        door,
        window,
    } = spec.openings;
    for (path, [width, height], least) in [
        ("lot.openings.entrance", entrance, 0.6),
        ("lot.openings.door", door, 0.6),
    ] {
        let fits = width.is_finite()
            && height.is_finite()
            && (least..=1.6).contains(&width)
            && (1.8..=clear - 0.1).contains(&height);
        if !fits {
            return Err(refuse(
                path,
                format!(
                    "a door is 0.6 to 1.6 m wide and 1.8 m high up to 0.1 m under the clear \
                     height, not {width} x {height} m"
                ),
            ));
        }
    }
    let [width, height, sill] = window;
    let fits = width.is_finite()
        && height.is_finite()
        && sill.is_finite()
        && (0.4..=2.0).contains(&width)
        && height >= 0.4
        && sill >= 0.1
        && sill + height <= clear - 0.1;
    if !fits {
        return Err(refuse(
            "lot.openings.window",
            format!(
                "a window is 0.4 to 2.0 m wide, 0.4 m high or more, its sill 0.1 m up or more and \
                 its head 0.1 m under the clear height, not {width} x {height} m at {sill} m"
            ),
        ));
    }
    if let Some(dress) = &spec.dress {
        if !(dress.inner_open.is_finite() && (0.0..=1.6).contains(&dress.inner_open)) {
            return Err(refuse(
                "lot.dress.inner_open",
                format!(
                    "an inner leaf stands 0 to 1.6 radians open, not {}",
                    dress.inner_open
                ),
            ));
        }
        let finishes = &dress.finishes;
        for (name, list) in [
            ("walls", &finishes.walls),
            ("floors", &finishes.floors),
            ("ceilings", &finishes.ceilings),
            ("trims", &finishes.trims),
        ] {
            for (k, finish) in list.iter().enumerate() {
                let path = format!("lot.dress.finishes.{name}[{k}]");
                crate::name(&finish.slot, &format!("{path}.slot"))?;
                if !(finish.weight.is_finite() && finish.weight > 0.0) {
                    return Err(refuse(
                        format!("{path}.weight"),
                        "a finish's weight is finite and positive",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// One storey's plan: its rooms with the requests each holds.
struct StoreyRooms {
    rooms: Vec<PlanRoom>,
    holds: Vec<Vec<usize>>,
}

/// Generate a building on a lot.
///
/// # Errors
///
/// Path `lot.footprint` (holes; an exterior corner outside 60 to 300 degrees; too small for the
/// program), `lot.storeys` (count, empty storey, not exactly one entrance on the ground),
/// `lot.storey_height`, `lot.core` (no place for a stair core), `lot.street_edge`, and anything
/// the floorplan, roof or facade refuse, under `lot.`. Deterministic: the same spec gives the
/// same recipe, byte for byte in RON, on one machine.
pub fn generate(spec: &LotSpec) -> Result<GeneratedBuilding, ValidationError> {
    validate(spec)?;
    let h = spec.storey_height;
    let storeys = spec.storeys.len();

    // 1. The principal frame.
    let theta = spec.footprint.principal_yaw();
    let turned = spec.footprint.transformed(-theta, DVec2::ZERO);
    let turned = snap_coordinates(turned.outer());
    let min = turned.iter().fold(DVec2::MAX, |m, p| m.min(*p));
    let local: Vec<[f64; 2]> = turned.iter().map(|p| (*p - min).to_array()).collect();
    let footprint = Footprint::new(local).map_err(under_lot)?;
    let frame =
        Pose::at((DQuat::from_rotation_y(theta) * DVec3::new(min.x, 0.0, min.y)).to_array())
            .rotated(DQuat::from_rotation_y(theta));
    let outer = footprint.outer().to_vec();
    let n = outer.len();

    // 2. The room line.
    let line = footprint.offset(EXTERIOR).map_err(|e| {
        refuse(
            "lot.footprint",
            format!("too small for its walls: {}", e.reason),
        )
    })?;
    let line = snap_coordinates(line.outer());
    let grid = Grid::of(&line);

    // 3. The street door.
    let street = spec.street_edge.map_or_else(
        || {
            let mut best = (0, 0.0);
            for i in 0..n {
                let length = outer[i].distance(outer[(i + 1) % n]);
                if length > best.1 + 1e-9 {
                    best = (i, length);
                }
            }
            best.0
        },
        |e| e as usize,
    );
    let grammar = spec.facade.clone().unwrap_or_else(|| {
        let mut grammar = default_facade(h);
        grammar.tiers[0].rows.by_edge.insert(
            format!("e{street}"),
            vec!["street".into(), "plain".into(), "blank".into()],
        );
        grammar
    });
    grammar.validate().map_err(under_lot)?;
    let edges: Vec<FacadeEdge> = (0..n)
        .map(|i| {
            FacadeEdge::along(
                format!("e{i}"),
                outer[i].to_array(),
                outer[(i + 1) % n].to_array(),
                0.0,
            )
        })
        .collect();
    let by_tier: BTreeMap<String, Vec<FacadeEdge>> = grammar
        .tiers
        .iter()
        .map(|t| (t.id.clone(), edges.clone()))
        .collect();
    let placements = grammar
        .place(&by_tier, (storeys - 1) as u32)
        .map_err(under_lot)?;
    let edge_dir = |i: usize| (outer[(i + 1) % n] - outer[i]).normalize();
    let inward = |i: usize| {
        let d = edge_dir(i);
        DVec2::new(-d.y, d.x)
    };
    let street_id = format!("e{street}");
    let along_street = placements
        .iter()
        .find(|p| p.tier.band == 0 && p.edge == street_id && p.slot.module == "entrance")
        .map_or_else(
            || outer[street].distance(outer[(street + 1) % n]) * 0.5,
            |p| p.slot.start + p.slot.width * 0.5,
        );
    let sizes = spec.openings;
    let door_face = outer[street] + edge_dir(street) * along_street;
    let door = door_face + inward(street) * EXTERIOR;
    let half = sizes.entrance[0] * 0.5;
    let door_span = (
        door - edge_dir(street) * half,
        door + edge_dir(street) * half,
    );

    // 4. The stair core.
    let core = if storeys > 1 {
        Some(self::core::place(
            &line,
            &grid,
            CoreShape::new(h),
            door_span,
            spec.seed,
        )?)
    } else {
        None
    };

    // 5 and 6. Rooms and doors, storey by storey.
    let mut report = LayoutReport::default();
    let mut plans: Vec<StoreyRooms> = Vec::with_capacity(storeys);
    let mut doors: Vec<Vec<(String, openings::PlannedDoor)>> = Vec::with_capacity(storeys);
    // Where the facade's bays put each storey's windows, so cuts keep clear of them.
    let bay_centre = |placement: &crate::facade::Placement| {
        let edge = placement.edge.strip_prefix('e')?.parse::<usize>().ok()?;
        Some((
            (placement.tier.y / h + 1e-9).floor() as usize,
            edge,
            outer[edge]
                + edge_dir(edge) * (placement.slot.start + placement.slot.width * 0.5)
                + inward(edge) * EXTERIOR,
        ))
    };
    let bays: Vec<(usize, usize, DVec2)> = placements
        .iter()
        .filter(|p| p.slot.module == "bay")
        .filter_map(bay_centre)
        .collect();
    // Where one facade module meets the next on the room line, storey by storey: the
    // joints a partition would rather meet the wall at.
    let joints: Vec<(usize, DVec2)> = placements
        .iter()
        .filter(|p| p.slot.module == "bay")
        .filter_map(|p| {
            let edge = p.edge.strip_prefix('e')?.parse::<usize>().ok()?;
            let s = (p.tier.y / h + 1e-9).floor() as usize;
            Some([p.slot.start, p.slot.start + p.slot.width].map(|t| {
                (
                    s,
                    outer[edge] + edge_dir(edge) * t + inward(edge) * EXTERIOR,
                )
            }))
        })
        .flatten()
        .collect();
    for (s, program) in spec.storeys.iter().enumerate() {
        let windows: Vec<DVec2> = bays.iter().filter(|b| b.0 == s).map(|b| b.2).collect();
        let storey_joints: Vec<DVec2> = joints.iter().filter(|j| j.0 == s).map(|j| j.1).collect();
        let (plan, storey_doors) = plan_storey(
            spec,
            s,
            program,
            &line,
            &grid,
            core.as_ref(),
            door,
            (&windows, &storey_joints),
            &mut report,
        )?;
        plans.push(plan);
        doors.push(storey_doors);
    }

    // 7. Windows: at the bay's centre, or slid along it, or none.
    let dress = spec.dress.as_ref();
    let [window_width, window_height, window_sill] = sizes.window;
    let mut windows: Vec<Vec<WindowSpec>> = vec![Vec::new(); storeys];
    let mut blinds: Vec<(String, usize, Pose)> = Vec::new();
    let runs: Vec<Vec<crate::floorplan::WallRun>> = plans
        .iter()
        .map(|p| wall_runs(&openings::room_specs(&p.rooms)).map_err(under_lot))
        .collect::<Result<_, _>>()?;
    let mut placed_windows: Vec<Vec<DVec2>> = vec![Vec::new(); storeys];
    for placement in placements.iter().filter(|p| p.slot.module == "bay") {
        let Some((s, edge, centre)) = bay_centre(placement) else {
            continue;
        };
        let id = format!(
            "w-{}-{}-{}",
            placement.tier.band, placement.edge, placement.slot.index
        );
        if s >= storeys {
            report.dropped_windows.push(id);
            continue;
        }
        let reach = ((placement.slot.width - window_width) * 0.5 - SLIDE_MARGIN).max(0.0);
        let mut offsets = vec![0.0];
        for k in 1..=SLIDE_STEPS {
            let o = SLIDE_STEP * f64::from(k);
            if o > reach + 1e-9 {
                break;
            }
            offsets.extend([o, -o]);
        }
        let fitted = offsets.iter().find_map(|&offset| {
            let at = centre + edge_dir(edge) * offset;
            let room = openings::window_room(&runs[s], &line, EXTERIOR, at, window_width)?;
            // A window may look onto a flight, but not out from behind its half landing.
            let behind_landing = core
                .as_ref()
                .is_some_and(|core| s + 1 < storeys && (-inward(edge)).dot(core.back()) > 0.99);
            let into_core = plans[s].rooms.iter().any(|p| p.core && p.id == room)
                && (dress.is_none() || behind_landing);
            let crowded = placed_windows[s]
                .iter()
                .any(|other| other.distance(at) < window_width + WINDOW_GAP - 1e-9);
            (!into_core && !crowded).then_some((offset, at, room))
        });
        let Some((offset, at, room)) = fitted else {
            report.dropped_windows.push(id.clone());
            if dress.is_some_and(|d| d.blind_bays) {
                let face = centre - inward(edge) * EXTERIOR;
                let pose = facade_pose(face, edge_dir(edge), s as f64 * h + window_sill);
                report.blind_bays.push(id.clone());
                blinds.push((id, s, pose));
            }
            continue;
        };
        if offset != 0.0 {
            report.slid_windows.push((id.clone(), offset));
        }
        placed_windows[s].push(at);
        report.windows.push(DoorOutcome {
            id: id.clone(),
            storey: s as u32,
            rooms: [Some(room.clone()), None],
            at: at.to_array(),
            width: window_width,
            height: window_height,
            sill: window_sill,
            normal: inward(edge).to_array(),
            leaf: None,
        });
        let mut window =
            WindowSpec::new(id, at.to_array()).dimensions(window_width, window_height, window_sill);
        if let Some(dress) = dress {
            let kind = room_kind(spec, s, &plans[s], &room);
            window = window.dressed(WindowDress {
                // A stool would reach the flight that stands 5 cm off the core's wall.
                stool: dress.window.stool && kind != RoomKind::Stair,
                curtains: dress.window.curtains
                    && matches!(kind, RoomKind::Living | RoomKind::Bedroom | RoomKind::Study),
                ..dress.window
            });
        }
        windows[s].push(window);
    }
    let entrance_room = openings::entrance_room(&runs[0], &line, EXTERIOR, door, sizes.entrance[0])
        .ok_or_else(|| {
            refuse(
                "lot.street_edge",
                format!(
                    "the street door at [{:.2}, {:.2}] does not fit one wall of edge {street}",
                    door.x, door.y
                ),
            )
        })?;

    // 8. The rooms' finishes, the doors and their leaves, and the floorplan.
    let finishes = choose_finishes(spec, &plans)?;
    let mut plan = Floorplan::new(&spec.id)
        .wall_thicknesses(EXTERIOR, PARTITION)
        .slab_thickness(SLAB);
    let bound = |slot: &str, default: &str| {
        spec.materials
            .get(slot)
            .map_or_else(|| default.to_owned(), Clone::clone)
    };
    for slot in SLOTS {
        plan = plan.material(slot, bound(slot, default_material(slot)));
    }
    if let Some(dress) = dress {
        for (slot, default) in DRESS_SLOTS {
            plan = plan.material(slot, bound(slot, default));
        }
        for slots in finishes.iter().flatten() {
            for (surface, slot) in slots.0.iter().enumerate() {
                if !SLOTS.contains(&slot.as_str()) {
                    plan = plan.material(slot, bound(slot, finish_default(surface)));
                }
            }
        }
        plan = plan
            .door_slot("door")
            .shutter_slot("shutter")
            .curtain_slot("curtain");
        if dress.far_glass {
            plan = plan.far_glass_slot("glass_far");
        }
    }
    for (slot, key) in &spec.materials {
        plan = plan.material(slot, key);
    }
    let kind_of = |s: usize, id: &str| room_kind(spec, s, &plans[s], id);
    report.doors.push(DoorOutcome {
        id: "entrance".into(),
        storey: 0,
        rooms: [Some(entrance_room.clone()), None],
        at: door.to_array(),
        width: sizes.entrance[0],
        height: sizes.entrance[1],
        sill: 0.0,
        normal: inward(street).to_array(),
        leaf: None,
    });
    let mut storey_plans = Vec::with_capacity(storeys);
    for s in 0..storeys {
        let elevation = s as f64 * h;
        let mut storey = StoreyPlan::new(format!("s{s}"), s as i32, elevation, h - SLAB);
        for (room, (slots, own_trim)) in plans[s].rooms.iter().zip(&finishes[s]) {
            let mut room_spec = RoomSpec::polygon(
                &room.id,
                room.ring.iter().map(DVec2::to_array),
                &slots[0],
                &slots[1],
                &slots[2],
            );
            if *own_trim {
                room_spec = room_spec.with_trim(&slots[3]);
            }
            storey = storey.room(room_spec);
        }
        if s == 0 {
            let mut entrance = DoorSpec::new("entrance", door.to_array())
                .size(sizes.entrance[0], sizes.entrance[1]);
            if let Some(dress) = dress.filter(|d| d.leaves) {
                entrance = entrance.with_leaf(DoorLeaf {
                    style: dress.street_leaf,
                    ..DoorLeaf::boarded().into_room(&entrance_room)
                });
            }
            storey = storey.door(entrance);
        }
        // How far each room is from the root of the storey's tree of doors: the tree's
        // doors come first, each from a room already reached.
        let mut depth: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, planned) in &doors[s] {
            let [a, b] = &planned.rooms;
            if depth.is_empty() {
                depth.insert(a, 0);
            }
            if let (Some(&d), false) = (depth.get(a.as_str()), depth.contains_key(b.as_str())) {
                depth.insert(b, d + 1);
            }
        }
        for (id, planned) in &doors[s] {
            let [a, b] = &planned.rooms;
            let mut spec_door =
                DoorSpec::new(id, planned.at.to_array()).size(sizes.door[0], sizes.door[1]);
            let core_door = plans[s]
                .rooms
                .iter()
                .any(|r| r.core && (r.id == *a || r.id == *b));
            if let Some(dress) = dress.filter(|d| d.leaves && !core_door) {
                let into = if depth.get(a.as_str()) > depth.get(b.as_str()) {
                    a
                } else {
                    b
                };
                let bath = kind_of(s, a) == RoomKind::Bath || kind_of(s, b) == RoomKind::Bath;
                spec_door = spec_door.with_leaf(DoorLeaf {
                    style: dress.inner_leaf,
                    ..DoorLeaf::boarded().into_room(into).standing_open(if bath {
                        0.0
                    } else {
                        dress.inner_open
                    })
                });
            }
            storey = storey.door(spec_door);
            let normal = runs[s]
                .iter()
                .filter(|run| run.back.is_some())
                .find_map(|run| {
                    let (p, q) = (DVec2::from_array(run.a), DVec2::from_array(run.b));
                    if partition::segment_distance(planned.at, p, q) > 1e-6 {
                        return None;
                    }
                    let d = (q - p).normalize();
                    let left = DVec2::new(-d.y, d.x);
                    Some(if run.front == *a { left } else { -left })
                })
                .unwrap_or(DVec2::X);
            report.doors.push(DoorOutcome {
                id: id.clone(),
                storey: s as u32,
                rooms: [Some(a.clone()), Some(b.clone())],
                at: planned.at.to_array(),
                width: sizes.door[0],
                height: sizes.door[1],
                sill: 0.0,
                normal: normal.to_array(),
                leaf: None,
            });
        }
        for window in std::mem::take(&mut windows[s]) {
            storey = storey.window(window);
        }
        if let (Some(core), true) = (&core, s >= 1) {
            let [x0, z0, x1, z1] = core.cutout();
            storey = storey.cutout(Cutout::rect(
                format!("well-{s}"),
                [x0, z0],
                [x1 - x0, z1 - z0],
            ));
        }
        storey_plans.push(storey);
    }
    // A wall refuses dress it has no room for: a leaf that would meet the next wall, curtains
    // or shutters with no wall beside a jamb. Give up that piece and try again.
    let mut retries = 0;
    let (mut builder, plan) = loop {
        let mut attempt = plan.clone();
        for storey in &storey_plans {
            attempt = attempt.storey(storey.clone());
        }
        match attempt.clone().into_builder() {
            Ok(builder) => break (builder, attempt),
            Err(error)
                if dress.is_some()
                    && retries < DRESS_RETRIES
                    && undress(&mut storey_plans, &error) =>
            {
                retries += 1;
            }
            Err(error) => return Err(under_lot(error)),
        }
    };

    // 9. Stairs and the guard rail at the top.
    if let Some(core) = &core {
        for s in 0..storeys {
            let elevation = s as f64 * h;
            if s + 1 < storeys {
                let id = format!("{}:stair-{s}", spec.id);
                let part = core
                    .shape
                    .stair(&id, &format!("stair-{s}"))
                    .build()
                    .map_err(under_lot)?;
                builder = builder.part(part).instance(
                    Instance::new(format!("stair-{s}"), &id)
                        .placed(core.pose(elevation))
                        .group(format!("s{s}")),
                );
                let (foot, head) = core.link_points(elevation);
                report.stair_links.push(StairLink {
                    instance: format!("stair-{s}"),
                    lower: format!("stair-{s}"),
                    upper: format!("stair-{}", s + 1),
                    foot,
                    head,
                    landing: core.landing_point(elevation),
                });
            } else {
                let id = format!("{}:rail-{s}", spec.id);
                let part = core.guard(&id, &format!("stair-{s}")).map_err(under_lot)?;
                builder = builder.part(part).instance(
                    Instance::new(format!("rail-{s}"), &id)
                        .placed(Pose::at([0.0, elevation, 0.0]))
                        .group(format!("s{s}")),
                );
            }
        }
    }

    // 10. Dressing.
    let plinth_id = format!("{}:plinth", spec.id);
    builder = builder
        .part(dress::plinth(&plinth_id, &outer, street, door_face, half).map_err(under_lot)?)
        .instance(Instance::new("plinth", &plinth_id).group("s0"));
    for s in 1..storeys {
        let id = format!("{}:course-{s}", spec.id);
        builder = builder
            .part(dress::string_course(&id, &outer, s as f64 * h).map_err(under_lot)?)
            .instance(Instance::new(format!("course-{s}"), &id).group(format!("s{s}")));
    }
    if !blinds.is_empty() {
        let id = format!("{}:blind", spec.id);
        builder = builder.part(dress::blind(&id, window_width, window_height).map_err(under_lot)?);
        for (bay, s, pose) in &blinds {
            builder = builder.instance(
                Instance::new(format!("blind-{bay}"), &id)
                    .placed(*pose)
                    .group(format!("s{s}")),
            );
        }
    }
    if dress.is_some_and(|d| d.doorstep) {
        let id = format!("{}:doorstep", spec.id);
        builder = builder
            .part(dress::doorstep(&id).map_err(under_lot)?)
            .instance(
                Instance::new("doorstep", &id)
                    .placed(facade_pose(door_face, edge_dir(street), 0.0))
                    .group("s0"),
            );
    }

    // 11. The roof.
    let roof_id = format!("{}:roof", spec.id);
    let build_roof = |roof: &RoofSpec| {
        roof.roof(&roof_id, footprint.clone())
            .gable_wall(EXTERIOR)
            .slots("roof", "facade", "trim")
            .build()
    };
    let roof = match build_roof(&spec.roof) {
        Ok(part) => part,
        Err(error) => {
            let pitch = match &spec.roof {
                RoofSpec::Mansard { upper, .. } => *upper,
                RoofSpec::Gable { pitch, .. } => *pitch,
                RoofSpec::Hip { .. } => return Err(under_lot(error)),
            };
            report.roof_fallback = Some(format!("{}: {}", error.path, error.reason));
            build_roof(&RoofSpec::Hip { pitch }).map_err(under_lot)?
        }
    };
    let eave = (storeys - 1) as f64 * h + h - SLAB;
    builder = builder
        .group(MergeGroup::new("roof").storey(storeys as i32))
        .part(roof)
        .instance(
            Instance::new("roof", &roof_id)
                .placed(Pose::at([0.0, eave, 0.0]))
                .group("roof"),
        );

    // 12. Build.
    let mut building = builder.build().map_err(under_lot)?;
    if dress.is_some() {
        building = merged_trim(building).map_err(under_lot)?;
    }
    for (s, plan) in plans.iter().enumerate() {
        let targets = targets(spec, s, plan);
        for (r, room) in plan.rooms.iter().enumerate() {
            let program = &spec.storeys[s].rooms;
            let area = ring_area(&room.ring);
            report.rooms.push(RoomOutcome {
                id: room.id.clone(),
                storey: s as u32,
                area,
                target_area: if room.core { area } else { targets[r] },
                merged_from: if plan.holds[r].len() > 1 {
                    plan.holds[r]
                        .iter()
                        .map(|&q| program[q].id.clone())
                        .collect()
                } else {
                    Vec::new()
                },
                kind: room_kind(spec, s, plan, &room.id),
                ring: room.ring.iter().map(DVec2::to_array).collect(),
                floor: s as f64 * h,
                height: h - SLAB,
                slots: finishes[s][r].0.clone(),
            });
        }
    }
    // Each leaf as the plan hung it: the hinge from the wall part's joint, moved onto the
    // partition's middle line for a door between rooms.
    for outcome in &mut report.doors {
        let storey = &storey_plans[outcome.storey as usize];
        let Some(leaf) = storey
            .doors
            .iter()
            .find(|d| d.id == outcome.id)
            .and_then(|d| d.leaf.as_ref())
        else {
            continue;
        };
        let into = leaf
            .into
            .clone()
            .or_else(|| outcome.rooms[0].clone())
            .unwrap_or_default();
        let hinge = building.recipe().instances.iter().find_map(|instance| {
            let part = building.part(&instance.part)?;
            let joint = part.joint(&outcome.id)?;
            Some(instance.pose.transform_point(joint.frame.translation))
        });
        let Some(hinge) = hinge else { continue };
        let mut hinge = DVec2::new(hinge.x, hinge.z);
        if outcome.rooms[1].is_some() {
            let normal = DVec2::from_array(outcome.normal);
            let swing = if outcome.rooms[0].as_deref() == Some(into.as_str()) {
                normal
            } else {
                -normal
            };
            hinge -= swing * PARTITION * 0.5;
        }
        outcome.leaf = Some(LeafOutcome {
            hinge: hinge.to_array(),
            into,
            open: leaf.open,
            initial: leaf.initial,
        });
    }
    Ok(GeneratedBuilding {
        building,
        frame,
        report,
        plan,
    })
}

/// Whether a plan element is trim a dressed house merges into its storey: the ceiling, the
/// cornice, the baseboards, the door casings, and at each window the frame, the sill, the
/// stool, the curtains and the shutters. The glass stays a piece of its own: it is drawn
/// blended, and blended pieces are sorted by their own origin.
fn is_merged_trim(id: &str) -> bool {
    id == "ceiling"
        || id == "cornice"
        || [
            "baseboard_",
            "door_casing_",
            "win_frame_",
            "win_sill_",
            "win_stool_",
            "curtains_",
            "shutters_",
        ]
        .iter()
        .any(|prefix| id.starts_with(prefix))
}

/// `building` with its trim in its storey's merge group, not each a piece of its own.
///
/// A `Floorplan` keeps every trim standalone, which costs a hand-authored building little. A
/// dressed farmhouse has 45 baseboards, a casing either side of every door, a frame, sill,
/// stool, curtains and shutters at most of its 18 windows, and a ceiling and cornice per room:
/// some 170 of its 290 pieces at level 0, and the sills and shutters again at level 1. Merged,
/// they cost one batch per storey, room and slot. Each touches or sinks into a wall, a floor or
/// a ceiling, or stands clear of everything, as the shutters do, so the union takes it in with
/// no coplanar face left over. A stand-in, such as the plain frame that replaces a barred one
/// from level 1, stays standalone.
fn merged_trim(building: Building) -> Result<Building, ValidationError> {
    let mut recipe = building.into_recipe();
    for part in &mut recipe.parts {
        for element in &mut part.elements {
            if is_merged_trim(&element.id) && !element.is_dynamic() && element.stand_in.is_none() {
                element.standalone = false;
            }
        }
    }
    recipe.build()
}

/// Each room's target area: its requests' share of the storey's floor outside the core.
fn targets(spec: &LotSpec, s: usize, plan: &StoreyRooms) -> Vec<f64> {
    let program = &spec.storeys[s].rooms;
    let usable: f64 = plan
        .rooms
        .iter()
        .filter(|r| !r.core)
        .map(|r| ring_area(&r.ring))
        .sum();
    let total: f64 = program.iter().map(|r| r.weight).sum();
    plan.holds
        .iter()
        .map(|held| usable * held.iter().map(|&q| program[q].weight).sum::<f64>() / total)
        .collect()
}

/// The frame of a point on the outer face at height `y`: `x` along the edge, `+Z` into the
/// building, as a `Floorplan` wall's frame is.
fn facade_pose(point: DVec2, along: DVec2, y: f64) -> Pose {
    let x = DVec3::new(along.x, 0.0, along.y);
    let z = DVec3::new(-along.y, 0.0, along.x);
    Pose::at([point.x, y, point.y]).rotated(DQuat::from_mat3(&glam::DMat3::from_cols(
        x,
        DVec3::Y,
        z,
    )))
}

/// What the room `id` of storey `s` is for: the core is a stair, any other room is its
/// first request's kind.
fn room_kind(spec: &LotSpec, s: usize, plan: &StoreyRooms, id: &str) -> RoomKind {
    plan.rooms
        .iter()
        .position(|r| r.id == id)
        .map_or(RoomKind::Other, |r| {
            if plan.rooms[r].core {
                RoomKind::Stair
            } else {
                plan.holds[r]
                    .first()
                    .map_or(RoomKind::Other, |&q| spec.storeys[s].rooms[q].room_kind())
            }
        })
}

/// Each room's slots, `[wall, floor, ceiling, trim]`, storey by storey, and whether the trim
/// is a finish of its own rather than the plan's.
///
/// Rooms are taken in recipe order, each from its own `SplitMix64`. A wall slot an earlier
/// neighbour on the storey wears is passed over while the room's kind allows another.
fn choose_finishes(
    spec: &LotSpec,
    plans: &[StoreyRooms],
) -> Result<Vec<Vec<([String; 4], bool)>>, ValidationError> {
    let plain = || {
        [
            "plaster".to_owned(),
            "floor".to_owned(),
            "ceiling".to_owned(),
            "trim".to_owned(),
        ]
    };
    let Some(dress) = &spec.dress else {
        return Ok(plans
            .iter()
            .map(|p| vec![(plain(), false); p.rooms.len()])
            .collect());
    };
    let lists = [
        &dress.finishes.walls,
        &dress.finishes.floors,
        &dress.finishes.ceilings,
        &dress.finishes.trims,
    ];
    let mut index = 0_u64;
    let mut out = Vec::with_capacity(plans.len());
    for (s, plan) in plans.iter().enumerate() {
        let shared = openings::shared_runs(&plan.rooms).map_err(under_lot)?;
        let mut chosen: Vec<([String; 4], bool)> = Vec::with_capacity(plan.rooms.len());
        for room in &plan.rooms {
            let kind = room_kind(spec, s, plan, &room.id);
            let mut rng = SplitMix64::new(spec.seed ^ 0x6669_6E69 ^ index);
            index += 1;
            let mut slots = plain();
            let mut own_trim = false;
            for (surface, list) in lists.iter().enumerate() {
                let mut allowed: Vec<&Finish> = list.iter().filter(|f| f.fits(kind)).collect();
                if surface == 0 {
                    let taken: BTreeSet<&str> = chosen
                        .iter()
                        .zip(&plan.rooms)
                        .filter(|(_, other)| {
                            shared.contains_key(&(room.id.clone(), other.id.clone()))
                        })
                        .map(|(c, _)| c.0[0].as_str())
                        .collect();
                    let fresh: Vec<&Finish> = allowed
                        .iter()
                        .copied()
                        .filter(|f| !taken.contains(f.slot.as_str()))
                        .collect();
                    if !fresh.is_empty() {
                        allowed = fresh;
                    }
                }
                let total: f64 = allowed.iter().map(|f| f.weight).sum();
                let mut pick = rng.unit() * total;
                let choice = allowed
                    .iter()
                    .find(|f| {
                        pick -= f.weight;
                        pick < 0.0
                    })
                    .or(allowed.last());
                if let Some(choice) = choice {
                    slots[surface].clone_from(&choice.slot);
                    own_trim |= surface == 3;
                }
            }
            chosen.push((slots, own_trim));
        }
        out.push(chosen);
    }
    Ok(out)
}

/// Give up the piece of dress `error` refuses, so the plan can be tried again; `false` when
/// the error is not one of dress, or there is nothing left to give up.
///
/// A leaf that would meet the next wall is hung on the other jamb first, then opens less,
/// 0.15 rad at a time, and is left out below 0.3 rad. Curtains, shutters and bars are left off
/// the window that cannot take them.
fn undress(storeys: &mut [StoreyPlan], error: &ValidationError) -> bool {
    use crate::floorplan::Hinge;
    for storey in storeys.iter_mut() {
        let Some(rest) = error.path.strip_prefix(&format!("storeys[{}].", storey.id)) else {
            continue;
        };
        for door in &mut storey.doors {
            let Some(field) = rest.strip_prefix(&format!("doors[{}].", door.id)) else {
                continue;
            };
            let Some(leaf) = door.leaf.as_mut() else {
                return false;
            };
            match field {
                "leaf.open" | "leaf.initial" => {
                    match leaf.hinge {
                        Hinge::Auto => leaf.hinge = Hinge::Left,
                        Hinge::Left => leaf.hinge = Hinge::Right,
                        _ => {
                            leaf.hinge = Hinge::Auto;
                            let lower = leaf.open - 0.15;
                            if lower < 0.3 {
                                door.leaf = None;
                            } else {
                                leaf.open = lower;
                                leaf.initial = leaf.initial.min(lower);
                            }
                        }
                    }
                    return true;
                }
                "size" => {
                    door.leaf = None;
                    return true;
                }
                _ => return false,
            }
        }
        for window in &mut storey.windows {
            let Some(field) = rest.strip_prefix(&format!("windows[{}].", window.id)) else {
                continue;
            };
            let dress = &mut window.dress;
            let gave = match field {
                "dress.curtains" => std::mem::take(&mut dress.curtains),
                "dress.shutters" => std::mem::take(&mut dress.shutters),
                "dress.bars" => {
                    dress.has_bars() && {
                        dress.bars = [1, 1];
                        true
                    }
                }
                _ => false,
            };
            return gave;
        }
    }
    false
}

/// Cut one storey into rooms and join them with doors.
#[allow(
    clippy::too_many_arguments,
    reason = "one storey of one lot, and what it needs"
)]
fn plan_storey(
    spec: &LotSpec,
    s: usize,
    program: &StoreyProgram,
    line: &[DVec2],
    grid: &Grid,
    core: Option<&Core>,
    door: DVec2,
    (windows, joints): (&[DVec2], &[DVec2]),
    report: &mut LayoutReport,
) -> Result<(StoreyRooms, Vec<(String, openings::PlannedDoor)>), ValidationError> {
    let path = format!("lot.storeys[{s}]");
    let mut grid = grid.clone();
    let mut pieces = match core {
        Some(core) => {
            for (axis, v) in [
                (0, core.rect[0]),
                (0, core.rect[2]),
                (1, core.rect[1]),
                (1, core.rect[3]),
            ] {
                grid.add(axis, v);
            }
            partition::carve(line, core.rect, core.lines_first, &grid).ok_or_else(|| {
                refuse(
                    "lot.core",
                    "the stair core does not lie inside the room line",
                )
            })?
        }
        None => vec![line.to_vec()],
    };
    let door_here = (s == 0).then_some(door);

    // The program, entrance first.
    let mut order: Vec<usize> = (0..program.rooms.len()).collect();
    order.sort_by_key(|&q| !program.rooms[q].entrance);
    let weights: Vec<f64> = program.rooms.iter().map(|r| r.weight).collect();

    // Merge away pieces too small to be rooms, and pieces beyond the program.
    loop {
        let small = |p: &Vec<DVec2>| !partition::roomy(p);
        let too_many = pieces.len() > order.len().min(MAX_PIECES);
        let candidate = pieces
            .iter()
            .enumerate()
            .filter(|(_, p)| too_many || small(p))
            .min_by(|a, b| ring_area(a.1).total_cmp(&ring_area(b.1)))
            .map(|(i, _)| i);
        let Some(i) = candidate.filter(|_| pieces.len() > 1) else {
            break;
        };
        let mut neighbours: Vec<(f64, usize)> = (0..pieces.len())
            .filter(|&j| j != i)
            .map(|j| (partition::shared_length(&pieces[i], &pieces[j]), j))
            .filter(|(l, _)| *l > 1e-6)
            .collect();
        neighbours.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let merged = neighbours
            .iter()
            .find_map(|&(_, j)| partition::union(&pieces[i], &pieces[j], &grid).map(|u| (j, u)));
        let Some((j, union)) = merged else {
            return Err(refuse(
                "lot.footprint",
                format!(
                    "storey {s} leaves a piece of floor too small for a room that joins no other"
                ),
            ));
        };
        pieces[j] = union;
        pieces.remove(i);
    }
    let usable: f64 = pieces.iter().map(|p| ring_area(p)).sum();
    if usable / (order.len() as f64) < 4.0 {
        return Err(refuse(
            "lot.footprint",
            format!(
                "storey {s} has {usable:.1} m² of floor for {} rooms",
                order.len()
            ),
        ));
    }

    // Share the requests among the pieces, the entrance to the piece with the street door.
    let entrance_piece = door_here.and_then(|d| {
        pieces
            .iter()
            .position(|p| partition::on_boundary(p, d, 1e-6))
    });
    let total: f64 = weights.iter().sum();
    let targets: Vec<f64> = weights.iter().map(|w| usable * w / total).collect();
    let areas: Vec<f64> = pieces.iter().map(|p| ring_area(p)).collect();
    let shares = assign(
        &areas,
        &targets,
        &order,
        entrance_piece.map(|p| (p, order[0])),
    );

    let mut ctx = Context {
        line,
        door: door_here,
        grid,
        windows: windows.to_vec(),
        window_clear: spec.openings.window[0] * 0.5 + 0.04 + 0.10 + PARTITION * 0.5,
        joints: joints.to_vec(),
        junctions: line
            .iter()
            .chain(pieces.iter().flatten())
            .copied()
            .collect(),
    };
    let mut rooms = Vec::new();
    let mut holds = Vec::new();
    for (piece, requests) in pieces.iter().zip(&shares) {
        for cut in partition::bisect(piece, requests, &weights, &mut ctx) {
            rooms.push(PlanRoom {
                id: format!("s{s}-{}", program.rooms[cut.requests[0]].id),
                ring: cut.ring,
                core: false,
            });
            holds.push(cut.requests);
        }
    }
    if let Some(core) = core {
        rooms.push(PlanRoom {
            id: format!("stair-{s}"),
            ring: rect_ring(core.rect),
            core: true,
        });
        holds.push(Vec::new());
    }

    // Doors on a tree from the street door or the stair; a room the tree misses joins a
    // neighbour and the storey is tried again.
    let root = match (s, core) {
        (0, _) | (_, None) => rooms
            .iter()
            .find(|r| partition::on_boundary(&r.ring, door, 1e-6))
            .map(|r| r.id.clone())
            .ok_or_else(|| refuse(&path, "no room holds the street door"))?,
        (_, Some(_)) => format!("stair-{s}"),
    };
    let strip = core.map_or([0.0; 4], Core::strip);
    loop {
        let room_of = |request: &str| {
            program
                .rooms
                .iter()
                .position(|r| r.id == request)
                .and_then(|q| {
                    holds
                        .iter()
                        .position(|held| held.contains(&q))
                        .map(|r| rooms[r].id.clone())
                })
        };
        let adjacent: Vec<[String; 2]> = spec
            .adjacent
            .iter()
            .filter_map(|[a, b]| match (room_of(a), room_of(b)) {
                (Some(a), Some(b)) if a != b => Some([a, b]),
                _ => None,
            })
            .collect();
        let mut unmet = Vec::new();
        match openings::plan_doors(
            &rooms,
            &root,
            strip,
            spec.openings.door[0],
            &adjacent,
            &mut unmet,
        )
        .map_err(under_lot)?
        {
            Doors::Reached(planned) => {
                report.unmet_adjacency.extend(unmet);
                let doors = planned
                    .into_iter()
                    .enumerate()
                    .map(|(k, d)| (format!("d-{s}-{k}"), d))
                    .collect();
                return Ok((StoreyRooms { rooms, holds }, doors));
            }
            Doors::Unreached(unreached) => {
                let shared = openings::shared_runs(&rooms).map_err(under_lot)?;
                let lost = unreached
                    .iter()
                    .find(|id| !rooms.iter().any(|r| r.core && &r.id == *id));
                let Some(lost) = lost else {
                    return Err(refuse(&path, "no door reaches the stair core"));
                };
                let i = rooms
                    .iter()
                    .position(|r| &r.id == lost)
                    .expect("an unreached room is a room");
                let mut neighbours: Vec<(f64, usize)> = rooms
                    .iter()
                    .enumerate()
                    .filter(|(j, r)| *j != i && !r.core)
                    .filter_map(|(j, r)| shared.get(&(lost.clone(), r.id.clone())).map(|l| (*l, j)))
                    .collect();
                neighbours.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
                let merged = neighbours.iter().find_map(|&(_, j)| {
                    partition::union(&rooms[i].ring, &rooms[j].ring, &ctx.grid).map(|u| (j, u))
                });
                let Some((j, union)) = merged else {
                    return Err(refuse(
                        &path,
                        format!("room {lost:?} has no door and no neighbour to join"),
                    ));
                };
                rooms[j].ring = union;
                let moved = std::mem::take(&mut holds[i]);
                holds[j].extend(moved);
                holds[j].sort_by_key(|&q| order.iter().position(|&o| o == q));
                rooms.remove(i);
                holds.remove(i);
            }
        }
    }
}

/// Give every piece at least one request, the entrance to its piece, so that each piece's area
/// is as near its requests' targets as can be: the worst ratio over the pieces, in log terms,
/// is smallest. Requests keep their program order within a piece.
///
/// Every assignment is tried while there are at most [`EXHAUSTIVE`] of them, which covers four
/// pieces and nine rooms. Past that the search would take minutes, so the largest request goes
/// first to the piece with the most floor left, and requests then move and swap between pieces
/// while that makes the worst ratio smaller.
fn assign(
    areas: &[f64],
    targets: &[f64],
    order: &[usize],
    entrance: Option<(usize, usize)>,
) -> Vec<Vec<usize>> {
    let p = areas.len();
    let r = order.len();
    if p == 1 {
        return vec![order.to_vec()];
    }
    let exhaustive = u32::try_from(r)
        .ok()
        .and_then(|r| p.checked_pow(r))
        .filter(|&combos| combos <= EXHAUSTIVE);
    let Some(combos) = exhaustive else {
        let choice = assign_greedily(areas, targets, order, entrance);
        let mut shares = vec![Vec::new(); p];
        for (k, &piece) in choice.iter().enumerate() {
            shares[piece].push(order[k]);
        }
        return shares;
    };
    let mut best: Option<(f64, Vec<usize>)> = None;
    let mut choice = vec![0_usize; r];
    for code in 0..combos {
        let mut c = code;
        for slot in &mut choice {
            *slot = c % p;
            c /= p;
        }
        if let Some((piece, request)) = entrance {
            let k = order
                .iter()
                .position(|&q| q == request)
                .expect("the entrance is requested");
            if choice[k] != piece {
                continue;
            }
        }
        let mut sums = vec![0.0; p];
        for (k, &piece) in choice.iter().enumerate() {
            sums[piece] += targets[order[k]];
        }
        if sums.iter().any(|&t| t <= 0.0) {
            continue;
        }
        let cost = areas
            .iter()
            .zip(&sums)
            .map(|(a, t)| (a / t).ln().abs())
            .fold(0.0, f64::max);
        if best.as_ref().is_none_or(|(b, _)| cost < *b - 1e-12) {
            best = Some((cost, choice.clone()));
        }
    }
    let choice = best.map_or_else(|| vec![0; r], |(_, c)| c);
    let mut shares = vec![Vec::new(); p];
    for (k, &piece) in choice.iter().enumerate() {
        shares[piece].push(order[k]);
    }
    shares
}

/// The piece each request goes to, past [`EXHAUSTIVE`]: largest request first to the piece with
/// the most floor left, then single moves and swaps between pieces while each makes the cost
/// smaller. The cost puts empty pieces first, then the worst log ratio, then the sum of squared
/// log ratios, so a move that helps a piece other than the worst still counts.
fn assign_greedily(
    areas: &[f64],
    targets: &[f64],
    order: &[usize],
    entrance: Option<(usize, usize)>,
) -> Vec<usize> {
    let p = areas.len();
    let r = order.len();
    let pinned = entrance
        .and_then(|(piece, request)| order.iter().position(|&q| q == request).map(|k| (k, piece)));
    let cost = |choice: &[usize]| {
        let mut sums = vec![0.0; p];
        for (k, &piece) in choice.iter().enumerate() {
            sums[piece] += targets[order[k]];
        }
        let empty = sums.iter().filter(|&&t| t <= 0.0).count();
        let logs: Vec<f64> = areas
            .iter()
            .zip(&sums)
            .filter(|(_, t)| **t > 0.0)
            .map(|(a, t)| (a / t).ln().abs())
            .collect();
        (
            empty,
            logs.iter().copied().fold(0.0, f64::max),
            logs.iter().map(|l| l * l).sum::<f64>(),
        )
    };
    let better = |a: (usize, f64, f64), b: (usize, f64, f64)| {
        a.0 < b.0
            || (a.0 == b.0 && (a.1 < b.1 - 1e-12 || (a.1 <= b.1 + 1e-12 && a.2 < b.2 - 1e-12)))
    };

    let mut choice = vec![usize::MAX; r];
    let mut left = areas.to_vec();
    if let Some((k, piece)) = pinned {
        choice[k] = piece;
        left[piece] -= targets[order[k]];
    }
    let mut by_size: Vec<usize> = (0..r).filter(|&k| choice[k] == usize::MAX).collect();
    by_size.sort_by(|&a, &b| {
        targets[order[b]]
            .total_cmp(&targets[order[a]])
            .then(a.cmp(&b))
    });
    for k in by_size {
        let piece = (0..p)
            .max_by(|&a, &b| left[a].total_cmp(&left[b]).then(b.cmp(&a)))
            .expect("at least two pieces");
        choice[k] = piece;
        left[piece] -= targets[order[k]];
    }

    let free = |k: usize| pinned.is_none_or(|(pin, _)| pin != k);
    let mut current = cost(&choice);
    // Each accepted step lowers the cost, so the loop ends; the bound keeps it short.
    for _ in 0..r * r {
        let mut step = None;
        'search: for k in (0..r).filter(|&k| free(k)) {
            for piece in (0..p).filter(|&piece| piece != choice[k]) {
                let mut next = choice.clone();
                next[k] = piece;
                let c = cost(&next);
                if better(c, current) {
                    step = Some((next, c));
                    break 'search;
                }
            }
            for j in (k + 1..r).filter(|&j| free(j) && choice[j] != choice[k]) {
                let mut next = choice.clone();
                next.swap(k, j);
                let c = cost(&next);
                if better(c, current) {
                    step = Some((next, c));
                    break 'search;
                }
            }
        }
        let Some((next, c)) = step else { break };
        choice = next;
        current = c;
    }
    choice
}
