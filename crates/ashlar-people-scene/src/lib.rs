//! Staged scenes for ashlar's people: a script of who goes where, says what and is seen
//! from where, planned ahead and read back at any moment.
//!
//! A [`Script`] has roles, marks on the ground, a track of [`Beat`]s for each role and a
//! track of [`Shot`]s for the camera. A scene at the bridge at dusk, cut down:
//!
//! ```
//! use ashlar_people_scene::Script;
//!
//! let script = Script::from_ron(r#"(
//!     roles: [(name: "day"), (name: "night")],
//!     marks: {
//!         "post": (at: (113.6, 65.7), facing: Some(90.0)),
//!         "beside": (at: (112.6, 65.0)),
//!     },
//!     tracks: {
//!         "day": [Look(Some(Role("night"))), Wait(Reached("night", "here")), Say(line: "All quiet.", for: 2.5)],
//!         "night": [Walk(to: "beside"), Point("here"), Face(Role("day")), Look(Some(Role("day")))],
//!     },
//!     camera: [
//!         (frame: TwoShot(a: "day", b: "night"), fov: 35.0, lasts: Reached("night", "here")),
//!         (frame: CloseUp(on: "day"), fov: 25.0, lasts: For(2.5)),
//!     ],
//! )"#).expect("a script");
//! assert!(script.check().is_ok());
//! ```
//!
//! Notice that nothing in it says when anything happens. The night watchman walks at his
//! own walk's speed, and the day watchman waits for him to arrive; the first shot lasts
//! until he does.
//!
//! [`Staged::plan`] works the whole scene out at once from the script, the people cast in
//! it as each stood when it began, and the game's [`Stage`]: its ground and its ways.
//! [`Staged::moment`] reads it back at any time, so a still at twelve seconds is the same
//! each time and a skip to the end puts everybody where the script leaves them. This
//! follows `ashlar-people-life`, which plans a day the same way.
//!
//! A moment is where each role's feet are, which way they face, their clip and the one
//! they are leaving, what they look at and the weights of their face's shapes, in the
//! terms of `ashlar-people-bevy`'s `PersonDrive`; and where the camera is. The crate has
//! no Bevy and no idea of a village. `ashlar-people-scene-bevy` plays a scene on spawned
//! people.

mod camera;
pub mod face;
mod plan;
mod script;
mod stage;

pub use camera::View;
pub use glam;
pub use plan::{ActorState, Cue, Fading, Moment, StageError, Staged, facing_of};
pub use script::{
    Beat, Expression, Frame, Mark, Move, Role, Script, ScriptError, Settings, Shot, Side, Target,
    Until, Way,
};
pub use stage::{Actor, ClipFacts, Gaze, Ground, Motion, OpenStage, Stage, Start};

/// The height of a person's eyes above their feet, near enough, metres: the eyes of an
/// actor the stage gives none, and how high above a mark a shot aimed at it aims.
pub const EYES: f32 = 1.55;

/// The longest a person takes to turn where they stand, seconds: a turn right about.
pub const TURN: f32 = 1.4;

#[cfg(test)]
mod tests;
