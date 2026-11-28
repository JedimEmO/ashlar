//! What a scene is played with: the people cast in it as they stand when it starts, and
//! the game's ground and ways.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};

/// What a stage says of the ground at a point.
///
/// A game that has no heights of its own and a game that has not loaded the ground at a
/// point yet are two answers: somebody on level ground stands at the height they stood at,
/// and somebody on ground not yet known is not shown at all, since any height a scene made
/// up for them would be wrong.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Ground {
    /// The ground is this high, metres.
    At(f32),
    /// The stage has no heights: the ground is level, and a person stands at the height
    /// they stood at, or the height their mark gives.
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

/// The game's world, as a scene asks it: how high the ground is, and the way from one
/// point to another.
///
/// Both have defaults, level ground at the height a person stood at and a straight line,
/// so a game with nothing better implements neither.
pub trait Stage {
    /// The ground at world `[x, z]`: its height, level, or not known yet.
    fn ground(&self, at: Vec2) -> Ground {
        let _ = at;
        Ground::Level
    }

    /// The ground under `at`, where `at.y` says which of several stacked floors is meant.
    /// [`ground`](Self::ground) by default.
    fn ground_3d(&self, at: Vec3) -> Ground {
        self.ground(Vec2::new(at.x, at.z))
    }

    /// The points a walk from `from` to `to` goes through, both ends included.
    fn path(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        vec![from, to]
    }

    /// The points a walk from `from` to `to` goes through, with heights. By default the
    /// points of [`path`](Self::path), rising evenly along it from `from.y` to `to.y`.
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
}

/// A stage with level ground and straight ways.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenStage;

impl Stage for OpenStage {}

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
    /// What they look at, if anything: the point, and the distances the look comes on
    /// over.
    pub look: Option<Gaze>,
}

/// A look: a point and the distances over which the head turns to it, as
/// `ashlar-people-bevy`'s `LookAt`.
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
    /// How high their eyes are above their feet, metres: what a look at them and a shot
    /// of them aim at. [`EYES`](crate::EYES) is near enough for a grown person.
    pub eyes: f32,
}
