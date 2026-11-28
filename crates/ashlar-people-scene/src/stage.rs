//! What a scene is played with: the people cast in it as they stand when it starts, and
//! the game's 3D ground, navigation ways, and camera occlusion.

use std::collections::BTreeMap;

use ashlar_people_nav::{End, GroundQuery, WorldStage};
use glam::{Vec2, Vec3};

/// What a stage says of the ground at a point.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Ground {
    /// The ground is this high, metres.
    At(f32),
    /// The stage has no heights: the ground is level, and a person keeps their tracked height.
    Level,
    /// The ground here is not known yet. Nobody is shown standing on it until it is.
    Unknown,
}

impl Ground {
    /// The height a person stands at here, `level` where the ground is level, and `None`
    /// where it is not known.
    #[must_use]
    pub const fn height(self, level: f32) -> Option<f32> {
        match self {
            Self::At(height) => Some(height),
            Self::Level => Some(level),
            Self::Unknown => None,
        }
    }
}

impl From<GroundQuery> for Ground {
    fn from(query: GroundQuery) -> Self {
        match query {
            GroundQuery::Sample(sample) => Self::At(sample.height),
            GroundQuery::Level => Self::Level,
            GroundQuery::Unknown | _ => Self::Unknown,
        }
    }
}

/// The game's world, as a scene asks it: how high the ground is, the way from one point
/// to another, and optional camera occlusion raycasts.
pub trait Stage {
    /// Planar ground at world `[x, z]`: its height, level, or not known yet.
    fn ground(&self, at: Vec2) -> Ground {
        let _ = at;
        Ground::Level
    }

    /// 3D floor-aware ground at `at` (using `at.y` to disambiguate stacked storeys).
    /// Defaults to [`ground`](Self::ground).
    fn ground_3d(&self, at: Vec3) -> Ground {
        self.ground(Vec2::new(at.x, at.z))
    }

    /// The points a walk from `from` to `to` goes through, both ends included.
    fn path(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        vec![from, to]
    }

    /// 3D points a walk from `from` to `to` goes through. Defaults to lifting [`path`](Self::path)
    /// linearly between `from.y` and `to.y`.
    fn path_3d(&self, from: Vec3, to: Vec3) -> Vec<Vec3> {
        let pts = self.path(Vec2::new(from.x, from.z), Vec2::new(to.x, to.z));
        if pts.len() <= 1 {
            return vec![from, to];
        }
        let mut cum = Vec::with_capacity(pts.len());
        let mut total = 0.0_f32;
        cum.push(0.0);
        for w in pts.windows(2) {
            total += w[0].distance(w[1]);
            cum.push(total);
        }
        pts.into_iter()
            .zip(cum)
            .map(|(p, d)| {
                let t = if total > 1e-5 { d / total } else { 0.0 };
                Vec3::new(p.x, from.y + (to.y - from.y) * t, p.y)
            })
            .collect()
    }

    /// Optional camera line-of-sight occlusion raycast from `target` (`from`) to camera
    /// `eye` (`to`). Returns `Some(t)` with `t in (0.0..1.0)` at the closest blocking wall,
    /// or `None` when clear.
    fn raycast_occlusion(&self, from: Vec3, to: Vec3) -> Option<f32> {
        let _ = (from, to);
        None
    }
}

/// A stage with level ground, straight ways, and no occluders.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenStage;

impl Stage for OpenStage {}

/// Adapter bridging any [`WorldStage`] from `ashlar-people-nav` directly into [`Stage`].
pub struct WorldStageAdapter<'a, W: WorldStage + ?Sized>(pub &'a W);

impl<W: WorldStage + ?Sized> Stage for WorldStageAdapter<'_, W> {
    fn ground(&self, at: Vec2) -> Ground {
        Ground::from(self.0.ground_3d(Vec3::new(at.x, 0.0, at.y)))
    }

    fn ground_3d(&self, at: Vec3) -> Ground {
        Ground::from(self.0.ground_3d(at))
    }

    fn path(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        self.0
            .path_3d(End::at(from), End::at(to), 0.0)
            .points()
            .to_vec()
    }

    fn path_3d(&self, from: Vec3, to: Vec3) -> Vec<Vec3> {
        self.0
            .path_3d(End::at_3d(from), End::at_3d(to), 0.0)
            .points_3d()
    }

    fn raycast_occlusion(&self, from: Vec3, to: Vec3) -> Option<f32> {
        self.0.raycast_occlusion(from, to)
    }
}

/// What a body is doing, in the terms of `ashlar-people-bevy`'s `Motion`.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Motion {
    /// Standing with no clip.
    #[default]
    Rest,
    /// A clip that travels, as far into it as they have walked, metres.
    Travel {
        /// The clip.
        clip: String,
        /// Metres into it.
        metres: f32,
    },
    /// A clip on the clock, seconds into it.
    Play {
        /// The clip.
        clip: String,
        /// Seconds into it.
        time: f32,
    },
}

/// What a scene needs to know of one clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipFacts {
    /// Seconds once through.
    pub duration: f32,
    /// Metres a second it travels; nothing for a clip that stands.
    pub speed: f32,
    /// Whether it loops.
    pub looped: bool,
}

/// How somebody stands when a scene starts: what their driver last wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    /// Where their feet are.
    pub at: Vec3,
    /// Which way they face, world `[x, z]`.
    pub facing: Vec2,
    /// Whether they are seen.
    pub seen: bool,
    /// What their body is doing.
    pub motion: Motion,
    /// What they look at, if anything.
    pub look: Option<Gaze>,
}

/// A look: a point and the distances over which the head turns to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gaze {
    /// The point.
    pub at: Vec3,
    /// Within this many metres the head turns all the way.
    pub near: f32,
    /// Beyond this many not at all.
    pub far: f32,
}

impl Gaze {
    /// A look from whatever distance.
    #[must_use]
    pub const fn always(at: Vec3) -> Self {
        Self {
            at,
            near: f32::INFINITY,
            far: f32::INFINITY,
        }
    }
}

/// One person cast in a role.
#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    /// How they stand when the scene starts.
    pub start: Start,
    /// The clip they walk in.
    pub gait: Option<String>,
    /// Every clip they have, by name.
    pub clips: BTreeMap<String, ClipFacts>,
    /// How high their eyes are above their feet, metres.
    pub eyes: f32,
}
