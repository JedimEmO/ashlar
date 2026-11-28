//! Shared 3D world query interface ([`WorldStage`]) unifying terrain/floor height sampling,
//! surface normals, navigation paths, and camera line-of-sight occlusion raycasts across
//! daily life and staged scenes.

use glam::Vec3;

use crate::{End, Walk};

/// Ground sample at a world position: elevation, surface normal, and optional storey.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundSample {
    /// Ground elevation `y`, metres.
    pub height: f32,
    /// Unit surface normal (`Vec3::Y` on flat floors).
    pub normal: Vec3,
    /// Building storey index, when standing inside a multi-storey structure.
    pub storey: Option<i32>,
}

impl GroundSample {
    /// Level ground at `height` with an upward normal.
    #[must_use]
    pub const fn flat(height: f32) -> Self {
        Self {
            height,
            normal: Vec3::Y,
            storey: None,
        }
    }

    /// Ground at `height` with a sloped surface normal (for terrain / stair IK).
    #[must_use]
    pub fn sloped(height: f32, normal: Vec3) -> Self {
        Self {
            height,
            normal: normal.normalize_or(Vec3::Y),
            storey: None,
        }
    }
}

/// Answer from [`WorldStage::ground_3d`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum GroundQuery {
    /// Known ground sample.
    Sample(GroundSample),
    /// Flat world with no height field: caller keeps its current height.
    Level,
    /// Ground at this location has not loaded yet; actors here stay hidden.
    Unknown,
}

impl GroundQuery {
    /// Resolved height, falling back to `fallback` for [`Self::Level`] and `None` for
    /// [`Self::Unknown`].
    #[must_use]
    pub const fn height(self, fallback: f32) -> Option<f32> {
        match self {
            Self::Sample(s) => Some(s.height),
            Self::Level => Some(fallback),
            Self::Unknown => None,
        }
    }

    /// Resolved surface normal (`Vec3::Y` for [`Self::Level`], `None` for [`Self::Unknown`]).
    #[must_use]
    pub const fn normal(self) -> Option<Vec3> {
        match self {
            Self::Sample(s) => Some(s.normal),
            Self::Level => Some(Vec3::Y),
            Self::Unknown => None,
        }
    }
}

/// Unified 3D world query interface shared by daily life (`ashlar-people-life`) and staged
/// scenes (`ashlar-people-scene`).
pub trait WorldStage: Send + Sync {
    /// Ground elevation, normal, and storey near 3D point `at` (using `at.y` to disambiguate
    /// stacked floors).
    fn ground_3d(&self, at: Vec3) -> GroundQuery {
        let _ = at;
        GroundQuery::Level
    }

    /// 3D navigable walk from `from` to `to`, keeping `lane` metres to the right where wide.
    fn path_3d(&self, from: End, to: End, lane: f32) -> Walk {
        let _ = lane;
        Walk::along_3d(&[from.position(), to.position()])
    }

    /// Optional occlusion raycast along the segment `from -> to` (used by staged scene
    /// cameras to pull forward in front of walls or pillars).
    ///
    /// Returns `Some(t)` with `t in (0.0..1.0)` at the closest blocking hit, or `None` when
    /// the line of sight is unobstructed.
    fn raycast_occlusion(&self, from: Vec3, to: Vec3) -> Option<f32> {
        let _ = (from, to);
        None
    }
}

/// Default open stage with flat ground, straight paths, and no occluders.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenWorldStage;

impl WorldStage for OpenWorldStage {}
