//! How ashlar's people find their way from one point to another.
//!
//! A [`Navigator`] answers one question: the way from here to there, as a [`Walk`], a
//! line a person walks from one end to the other. A walk knows its length, where a
//! walker is after so many metres, and which way they face there. That is all a plan
//! of somebody's day needs from a map.
//!
//! [`Ways`] is the first navigator: a graph of nodes and the ways between them, drawn
//! by hand, with the shortest way between every two nodes worked out once. A walker
//! keeps to the right of a way, and goes straight over a narrow node: a gate, a
//! doorstep. A game with a navigation mesh supplies its own navigator instead.
//!
//! The crate knows nothing about a renderer, a village or a day.

mod walk;
mod ways;

use glam::Vec2;

pub use walk::Walk;
pub use ways::{Ways, WaysError};

/// How far to the right of a way's line a person walks, metres.
pub const KEEP_RIGHT: f32 = 0.9;

/// One end of a walk: the point stood at, and the node of a drawn graph it is come to
/// and left by, where the caller knows one.
///
/// A navigator that has no nodes ignores `node`. [`Ways`] takes the nearest node to
/// `at` when it is `None`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    /// World `[x, z]`.
    pub at: Vec2,
    /// The node it is reached by.
    pub node: Option<u16>,
}

impl End {
    /// A point reached by whatever way is nearest.
    #[must_use]
    pub const fn at(at: Vec2) -> Self {
        Self { at, node: None }
    }

    /// A point reached by `node`.
    #[must_use]
    pub const fn by(at: Vec2, node: u16) -> Self {
        Self {
            at,
            node: Some(node),
        }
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
