//! Things for ashlar buildings: books, chests, beds and cups with a family, a stable id and a
//! place.
//!
//! A furnished house is still empty until something stands on its furniture. This crate is
//! the machinery for that, and the families themselves are content: a game writes its own,
//! or starts from the reference families in the showcase.
//!
//! The pieces, in the order a content step uses them:
//!
//! - a [`Family`] makes one kind of thing in one style from a [`ThingRequest`]; a [`Kit`]
//!   holds families and maps roles (`book`) to them (`village:book`);
//! - a [`ThingClass`] says how far a kind of thing is drawn, how it coarsens and what casts;
//! - [`dress`] places things on a furnishing by [`DressRule`], [`on_surface`] on one socket
//!   of any building, and [`by_hand`] anywhere; all three give [`Placement`]s with stable
//!   [`ThingId`]s;
//! - the game edits that list through [`Overrides`] and [`check`]s it;
//! - after the furniture is dressed, [`dress_floors`], [`dress_walls`] and [`dress_contents`]
//!   stand things on free floor, hang them on free wall and fill what they placed, by rules
//!   a [`Household`] selects, and [`walkable`] and [`overlaps`] say the room still works;
//! - outside, [`dress_lot`] stands a yard's things on the ground of a [`Lot`], and
//!   [`lay_run`] and [`build_run`] make its fence in a [`RunStyle`];
//! - [`apply()`] makes each thing and adds it to the building merged, instanced loose or
//!   unique loose, as the game's closure says, and hands back the thing files to cook;
//!   [`apply_with`] bakes each loose file under its [`Exposure`] and writes its [`Twin`]s.
//!
//! ```
//! use ashlar::{Element, Geometry, Part, Pose, SocketSurface, ThingMeta, ValidationError};
//! use ashlar_things::{
//!     Arrangement, Family, Kit, ParamSpec, SplitMix64, StateSpec, Thing, ThingClass,
//!     ThingRequest, arrange,
//! };
//!
//! /// A box the size of a cup.
//! struct Cup(ThingClass);
//!
//! impl Family for Cup {
//!     fn id(&self) -> &str { "example:cup" }
//!     fn kind(&self) -> &str { "cup" }
//!     fn class(&self) -> &ThingClass { &self.0 }
//!     fn params(&self) -> &[ParamSpec] { &[] }
//!     fn states(&self) -> &[StateSpec] { &[] }
//!     fn variants(&self) -> u32 { 1 }
//!     fn footprint(&self, _: &ThingRequest) -> [f64; 3] { [0.08, 0.1, 0.08] }
//!     fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
//!         let [a, u, d] = self.footprint(request);
//!         let body = Geometry::cuboid([a, u, d]).placed(Pose::at([-a / 2.0, 0.0, 0.0]));
//!         Ok(Thing {
//!             part: Part::builder("example:cup").element(Element::new("body", body, "clay")).build()?,
//!             meta: ThingMeta { bounds: [[-a / 2.0, 0.0, 0.0], [a / 2.0, u, d]], ..ThingMeta::default() },
//!         })
//!     }
//! }
//!
//! let kit = Kit::new().with(Cup(ThingClass::small())).role("cup", "example:cup");
//! let shelf = SocketSurface::new([0.6, 0.3]).clear(0.2);
//! let row = Arrangement::Row { role: "cup".into(), fill: [1.0, 1.0], gap: [0.02, 0.02], lean: 0.0, lying: 0.0 };
//! let cups = arrange(&row, &shelf, &kit, 1.0, &mut SplitMix64::new(7))?;
//! assert_eq!(cups.len(), 6, "six 8 cm cups and five 2 cm gaps fill 60 cm");
//! # Ok::<(), ValidationError>(())
//! ```
//!
//! No Bevy, no IO and no kernel: the crate makes recipes and placements, and the content
//! step cooks them.

mod apply;
mod arrange;
mod class;
mod clearance;
mod dress;
mod family;
mod floor;
mod household;
mod id;
mod lot;
mod run;

pub use apply::{ApplyOptions, Disposition, Dressed, Exposure, Twin, apply, apply_with};
pub use arrange::{
    Around, Arranged, Arrangement, SettingItem, arrange, arrange_around, fits, fits_within,
    footprint_corners, plan_quad, quads_overlap,
};
pub use class::{ClassLevel, ThingClass};
pub use clearance::{outside_rooms, overlaps};
pub use dress::{
    DressRule, Dressing, Overrides, Placement, Source, SurfaceRequest, by_hand, check, dress,
    on_surface,
};
pub use family::{
    FLAT, Family, HUNG, Kit, LEANING, ParamRange, ParamSpec, REST, StateSpec, Thing, ThingRequest,
    UPRIGHT, Value,
};
pub use floor::{
    Anchor, ContentRule, FloorPlan, FloorRule, Over, STOOL_TOP, Side2, SillRule, Span, WAY_RADIUS,
    WallRule, dress_contents, dress_floors, dress_sills, dress_walls, floor_plan, walkable,
};
pub use household::{Household, Occupation, Ruled, When, select};
pub use id::{SplitMix64, ThingId, fnv1a};
pub use lot::{
    Ground, Lot, LotDoor, Way, YardAnchor, YardRule, YardZone, along, boundary_run, dress_lot,
};
pub use run::{
    Bay, Gate, GateKind, Opening, Run, RunSpec, RunStyle, Station, StationKind, build_run, lay_run,
};
