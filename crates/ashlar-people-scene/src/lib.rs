//! Staged scenes for ashlar's people: a script of who goes where, says what and is seen
//! from where, planned ahead and read back at any moment.

mod camera;
pub mod face;
mod plan;
mod script;
mod stage;

pub use ashlar_people_nav as nav;
pub use camera::View;
pub use glam;
pub use plan::{ActorState, Cue, Fading, Moment, StageError, Staged, facing_of};
pub use script::{
    Beat, Expression, Frame, Mark, Move, Role, Script, ScriptError, Settings, Shot, Side, Target,
    Until, Way,
};
pub use stage::{
    Actor, ClipFacts, Gaze, Ground, Motion, OpenStage, Stage, Start, WorldStageAdapter,
};

/// The height of a person's eyes above their feet, near enough, metres.
pub const EYES: f32 = 1.55;

/// The longest a person takes to turn where they stand, seconds: a turn right about.
pub const TURN: f32 = 1.4;

#[cfg(test)]
mod tests;
