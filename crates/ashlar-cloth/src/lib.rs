//! Cloth and cushions for the ashlar content step: a sheet draped over what it
//! falls on, and an inflated shell for a pillow or a mattress. Both write an
//! [`ashlar::Shape::Grid`], a closed solid made from a grid of points, so what
//! the kernel, the cache key and the level-of-detail ladder see is plain data.
//!
//! [`hang()`] is a drape held by a rod, a line, a frame or a hook, with a ladder of calmer
//! tries for a sheet that folds through itself.
//!
//! [`drape()`] relaxes a sheet of particles under gravity by position-based
//! dynamics, once, when the content step cooks. [`cushion()`] is closed form: a
//! rounded plan, a crown, a seam, pinched ears, dents and button tufts. Both
//! are seeded and single-threaded, and the solver's loop keeps to
//! `+ - * / sqrt` in `f64` in one fixed order, so the same spec gives the
//! same bytes on one machine.
//!
//! The crate links no Bevy, does no file IO and links no solid kernel.
//!
//! ```
//! use ashlar::Pose;
//! use ashlar_cloth::{ClothSpec, Collider, drape};
//!
//! // A 60 cm cloth dropped on a 40 cm box with rounded edges.
//! let cloth = drape(&ClothSpec {
//!     size: [0.6, 0.6],
//!     spacing: 0.05,
//!     start: Pose::at([-0.3, 0.45, -0.3]),
//!     colliders: vec![Collider::RoundBox {
//!         pose: Pose::at([0.0, 0.2, 0.0]),
//!         half: [0.2, 0.2, 0.2],
//!         rounding: 0.02,
//!     }],
//!     steps: 60,
//!     ..ClothSpec::default()
//! })?;
//! assert!(cloth.report.stretch < 1.15);
//! cloth.geometry().check()?;
//! # Ok::<(), ashlar::ValidationError>(())
//! ```

pub mod cushion;
pub mod drape;
pub mod hang;

pub use cushion::{CushionSpec, Dent, cushion};
pub use drape::{ClothSpec, Collider, DrapeReport, Draped, Edge, Fold, Pin, Rumple, drape};
pub use hang::{HangSpec, Hold, Weight, hang, hang_ladder};
