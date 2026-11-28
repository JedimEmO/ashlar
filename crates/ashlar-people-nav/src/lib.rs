//! How ashlar's people find their way from one point to another.
//!
//! - [`Walk`]: a 3D floor-aware polyline walked from end to end, with corner-rounding
//!   headings and exact planar/3D arc-length sampling.
//! - [`Ways`]: a sparse A\* waypoint graph with $O(1)$ connected-component queries,
//!   multi-storey awareness, wall-segment LOS protection when joining or leaving the graph,
//!   and automatic derivation from [`ashlar::CookedBuilding`] rooms and portals
//!   ([`BuildingNav`]).
//! - [`avoid`]: local 2D ORCA (Optimal Reciprocal Collision Avoidance) velocity steering so
//!   walking crowds flow smoothly around each other and stationary obstacles.
//! - [`WorldStage`]: the shared 3D world query interface (ground height/normal/storey,
//!   navigation paths, and camera occlusion raycasts) consumed by both daily life and staged
//!   scenes.
//!
//! Pure Rust: zero Bevy, zero solid kernel.

pub mod avoid;
pub mod building;
pub mod stage;
mod walk;
mod ways;

use glam::{Vec2, Vec3};

pub use avoid::{AvoidanceConfig, CrowdAgent, avoid_velocity};
pub use building::{BuildingNav, NavPortal, RoomNavBuilder, StairLink};
pub use stage::{GroundQuery, GroundSample, OpenWorldStage, WorldStage};
pub use walk::Walk;
pub use ways::{Ways, WaysError};

/// How far to the right of a way's line a person walks, metres.
pub const KEEP_RIGHT: f32 = 0.9;

/// One end of a walk: the point stood at (2D `[x, z]` plus optional height and storey), and
/// the node of a drawn graph it is reached by when the caller knows one.
///
/// A navigator that has no nodes ignores `node`. [`Ways`] picks the nearest visible node
/// matching `storey` (or nearest in 3D with vertical penalty) when `node` is `None`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    /// World `[x, z]`.
    pub at: Vec2,
    /// World vertical height `y` (metres); `0.0` for planar 2D callers.
    pub y: f32,
    /// Optional building storey index for multi-floor disambiguation.
    pub storey: Option<i32>,
    /// The graph node it is reached by, if known.
    pub node: Option<u16>,
}

impl End {
    /// A planar 2D point reached by whatever way is nearest.
    #[must_use]
    pub const fn at(at: Vec2) -> Self {
        Self {
            at,
            y: 0.0,
            storey: None,
            node: None,
        }
    }

    /// A planar 2D point reached by `node`.
    #[must_use]
    pub const fn by(at: Vec2, node: u16) -> Self {
        Self {
            at,
            y: 0.0,
            storey: None,
            node: Some(node),
        }
    }

    /// A 3D point reached by whatever way is nearest.
    #[must_use]
    pub const fn at_3d(pos: Vec3) -> Self {
        Self {
            at: Vec2::new(pos.x, pos.z),
            y: pos.y,
            storey: None,
            node: None,
        }
    }

    /// A 3D point on a specific building storey.
    #[must_use]
    pub const fn on_storey(pos: Vec3, storey: i32) -> Self {
        Self {
            at: Vec2::new(pos.x, pos.z),
            y: pos.y,
            storey: Some(storey),
            node: None,
        }
    }

    /// A 3D point reached by a specific `node`.
    #[must_use]
    pub const fn by_3d(pos: Vec3, node: u16) -> Self {
        Self {
            at: Vec2::new(pos.x, pos.z),
            y: pos.y,
            storey: None,
            node: Some(node),
        }
    }

    /// Full 3D world position `(at.x, y, at.y)`.
    #[must_use]
    pub const fn position(&self) -> Vec3 {
        Vec3::new(self.at.x, self.y, self.at.y)
    }

    /// Attaches a storey hint to this end.
    #[must_use]
    pub const fn with_storey(mut self, storey: Option<i32>) -> Self {
        self.storey = storey;
        self
    }
}

/// Finds the way from one point to another.
///
/// The answer is a [`Walk`] that starts exactly at `from` and ends exactly at `to`, so
/// whoever walks it does not jump at either end. Where there is no way between them, a
/// navigator gives the straight line, and [`joined`](Self::joined) says so beforehand.
pub trait Navigator: Send + Sync {
    /// The walk from `from` to `to`, keeping `lane` metres to the right of the way's
    /// middle where the way is wide enough. A navigator with no lanes ignores `lane`.
    fn walk(&self, from: End, to: End, lane: f32) -> Walk;

    /// Whether `to` can be walked to from `from`.
    fn joined(&self, from: End, to: End) -> bool;
}
