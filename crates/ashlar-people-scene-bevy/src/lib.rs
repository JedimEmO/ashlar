//! The Bevy side of staged scenes: a scene's file as an asset, and a scene played on
//! spawned people.
//!
//! `ashlar-people-scene` plans a scene ahead from its script and reads it back at any
//! time. This crate plays one. Spawn a [`ScenePlay`] with the script's handle and the
//! people cast in it:
//!
//! ```no_run
//! # use bevy::prelude::*;
//! # use ashlar_people_scene_bevy::ScenePlay;
//! fn change_the_watch(mut commands: Commands, server: Res<AssetServer>) {
//! #   let (day, night) = (Entity::PLACEHOLDER, Entity::PLACEHOLDER);
//!     commands.spawn(
//!         ScenePlay::new(server.load("scenes/watch.scene.ron"))
//!             .cast("day", day)
//!             .cast("night", night),
//!     );
//! }
//! ```
//!
//! Once the script has loaded and everybody cast has been spawned, the scene
//! [claims](ashlar_people_bevy::Claims) each of them as `"scene"` in
//! [`DrivePeople::Claim`](ashlar_people_bevy::DrivePeople::Claim), before any everyday
//! driver writes them that frame, and plans itself from where they stand. From then on it
//! writes their [`PersonDrive`](ashlar_people_bevy::PersonDrive) and their
//! [`PersonFace`](ashlar_people_bevy::PersonFace) each frame in [`PlayScenes`], after
//! [`DrivePeople::Write`](ashlar_people_bevy::DrivePeople::Write) and before
//! [`DrivePeople::Apply`](ashlar_people_bevy::DrivePeople::Apply). At its end it lets them
//! go where it leaves them, and whatever drove them before has them again: a villager
//! walks back into their day from there.
//!
//! The scene has its own clock. [`ScenePlay::pause`], [`ScenePlay::skip`],
//! [`ScenePlay::stop`] and [`ScenePlay::hold_at`] work it, and a still held at a time is
//! the same each time. What happens in it comes to the game as [`SceneEvent`]s: it
//! started, a line was said, a cue, it ended, it was skipped.
//!
//! The scene does not own the game's camera. Its camera is [`SceneView`] each frame, the
//! view of the strongest scene playing with shots, and a camera with [`SceneCamera`] on it
//! is put there while one plays and put back after.
//!
//! What the game says to it is its ground and its ways, by [`SceneStage`], which the game
//! implements on a resource of its own and names in [`ScenePlugin`].
//!
//! A person something stronger claims during a scene is lost to it. A role the script
//! says is optional is let go for good and the scene carries on without them; any other
//! stops the scene, and everybody in it is let go where they stand.

mod camera;
mod play;

use std::{borrow::Cow, collections::BTreeMap};

use ashlar_people_bevy::HeadAsset;
pub use ashlar_people_scene as scene;
pub use ashlar_people_scene::Ground;
use ashlar_people_scene::{Cue, Script, Staged, View};
use bevy::{
    asset::{AssetLoader, LoadContext, io::Reader},
    prelude::*,
};
pub use camera::SceneCamera;

/// The name a scene claims its people by, unless it is given another.
pub const SCENE: &str = "scene";

/// How strongly a scene claims its people, unless it is given another priority.
pub const PRIORITY: i32 = 100;

/// The extension a scene is written under.
pub const SCENE_EXTENSION: &str = "scene.ron";

/// A scene's script, as a Bevy asset.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct SceneAsset(pub Script);

/// Reads `.scene.ron` files, and checks that everything a script names is in it.
#[derive(Default, TypePath)]
pub struct SceneLoader;

impl AssetLoader for SceneLoader {
    type Asset = SceneAsset;
    type Settings = ();
    type Error = SceneLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        _context: &mut LoadContext<'_>,
    ) -> Result<SceneAsset, SceneLoadError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let text = String::from_utf8_lossy(&bytes);
        let script = Script::from_ron(&text)?;
        script.check()?;
        Ok(SceneAsset(script))
    }

    fn extensions(&self) -> &[&str] {
        &[SCENE_EXTENSION]
    }
}

/// Why a scene's file did not load.
#[derive(Debug, thiserror::Error)]
pub enum SceneLoadError {
    /// The file could not be read.
    #[error("the scene's file did not read: {0}")]
    Io(#[from] std::io::Error),
    /// The file is not a scene.
    #[error("the scene's file is not a scene: {0}")]
    Ron(#[from] ron::error::SpannedError),
    /// The script names something it does not have, or a number it cannot play.
    #[error("the scene's script does not hold together: {0}")]
    Script(#[from] ashlar_people_scene::ScriptError),
}

/// The game's world as a scene asks it, on a resource the game names in [`ScenePlugin`]:
/// how high the ground is, and the way from one point to another.
pub trait SceneStage: Resource {
    /// The ground at world `[x, z]`: its height; [`Ground::Level`] for a game with no
    /// heights, where a person keeps the height they had; or [`Ground::Unknown`] where the
    /// game has not loaded it yet, where a person is not shown, and one waiting to come on
    /// at an entrance there is not spawned, until it is known.
    fn ground(&self, at: Vec2) -> Ground {
        let _ = at;
        Ground::Level
    }

    /// The ground under `at`, where `at.y` says which of several stacked floors is meant.
    /// [`ground`](Self::ground) by default.
    fn ground_3d(&self, at: Vec3) -> Ground {
        self.ground(at.xz())
    }

    /// The points a walk from `from` to `to` goes through, both ends included, for a
    /// walk the script says is found. A straight line by default.
    fn path(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        vec![from, to]
    }
}

/// Level ground and straight ways, for a game with nothing better.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct OpenGround;

impl SceneStage for OpenGround {}

/// A [`SceneStage`] as the planner asks it.
pub(crate) struct StageOf<'a, S>(pub(crate) &'a S);

impl<S: SceneStage> ashlar_people_scene::Stage for StageOf<'_, S> {
    fn ground(&self, at: Vec2) -> Ground {
        self.0.ground(at)
    }

    fn ground_3d(&self, at: Vec3) -> Ground {
        self.0.ground_3d(at)
    }

    fn path(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        self.0.path(from, to)
    }
}

/// What happened in a scene.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Happening {
    /// It started: everybody cast is claimed and the plan is made.
    Started,
    /// A cue of the script came: a line, a named cue, a point reached, a cut.
    Cue(Cue),
    /// Somebody stronger took a role's person over, and the scene let them go.
    Lost(String),
    /// It was skipped to its end.
    Skipped,
    /// It was stopped, or lost a role it could not go on without, and let everybody go
    /// where they stood.
    Stopped,
    /// It ended, and let everybody go.
    Ended,
    /// It could not be played, and why.
    Failed(String),
}

/// What happened in which scene, as it happened.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct SceneEvent {
    /// The [`ScenePlay`]'s entity.
    pub scene: Entity,
    /// What happened.
    pub what: Happening,
}

/// The camera the scene playing wants this frame, or `None` while no scene with shots
/// plays. Where two with shots play at once, the one of the higher priority has it. A game
/// that drives its own camera reads it; [`SceneCamera`] does it for one.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneView(pub Option<View>);

/// A scene to play, on an entity of its own.
///
/// It waits until its script has loaded and everybody cast has been spawned, and then
/// plays. A role cast with somebody not yet spawned, who has an entrance in the script,
/// is put there while the scene waits, and seen there once the game knows the ground
/// there, so a game that spawns people only near has them spawned standing on it. One who
/// has not come after [`ScenePlay::WAIT`] seconds is left out if the role is optional,
/// and the scene fails if it is not.
#[derive(Component, Debug)]
pub struct ScenePlay {
    /// The script.
    pub script: Handle<SceneAsset>,
    /// Who plays each role, by the role's name.
    pub cast: BTreeMap<String, Entity>,
    /// Heads for close-ups, by role: each is asked for while the scene waits, so it has
    /// loaded by the first frame, and put on its person as a
    /// [`CloseUp`](ashlar_people_bevy::CloseUp) while it plays.
    pub close_ups: BTreeMap<String, String>,
    /// The name the scene claims its people by.
    pub claim: Cow<'static, str>,
    /// How strongly.
    pub priority: i32,
    pub(crate) clock: f32,
    pub(crate) paused: bool,
    pub(crate) asked: Option<Asked>,
    pub(crate) preloaded_heads: BTreeMap<String, Handle<HeadAsset>>,
    pub(crate) phase: Phase,
}

/// What the game asked a scene to do since it last played a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Asked {
    Skip,
    Stop,
}

/// Where a scene is.
#[derive(Debug)]
pub(crate) enum Phase {
    /// Waiting for the script and the people, for so many seconds.
    Waiting(f32),
    /// Playing.
    Playing(Box<play::Playing>),
    /// Over.
    Over,
}

impl ScenePlay {
    /// Seconds a scene waits for its people to be spawned.
    pub const WAIT: f32 = 10.0;

    /// The scene `script`, with nobody cast yet.
    #[must_use]
    pub fn new(script: Handle<SceneAsset>) -> Self {
        Self {
            script,
            cast: BTreeMap::new(),
            close_ups: BTreeMap::new(),
            claim: Cow::Borrowed(SCENE),
            priority: PRIORITY,
            clock: 0.0,
            paused: false,
            asked: None,
            preloaded_heads: BTreeMap::new(),
            phase: Phase::Waiting(0.0),
        }
    }

    /// Casts `person` as `role`.
    #[must_use]
    pub fn cast(mut self, role: impl Into<String>, person: Entity) -> Self {
        self.cast.insert(role.into(), person);
        self
    }

    /// Draws `role` with the head at `path` while the scene plays.
    #[must_use]
    pub fn close_up(mut self, role: impl Into<String>, path: impl Into<String>) -> Self {
        self.close_ups.insert(role.into(), path.into());
        self
    }

    /// Claims the scene's people at `priority`.
    #[must_use]
    pub const fn at_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    /// Stops the scene's clock.
    pub const fn pause(&mut self) {
        self.paused = true;
    }

    /// Starts it again.
    pub const fn resume(&mut self) {
        self.paused = false;
    }

    /// Whether the clock is stopped.
    #[must_use]
    pub const fn paused(&self) -> bool {
        self.paused
    }

    /// Skips to the end: everybody is put where the script leaves them, and let go.
    pub const fn skip(&mut self) {
        self.asked = Some(Asked::Skip);
    }

    /// Stops the scene where it is: everybody is let go where they stand.
    pub const fn stop(&mut self) {
        self.asked = Some(Asked::Stop);
    }

    /// Puts the clock at `seconds` and stops it there, for a still. The moment is the
    /// script's at that time, whatever was played before it. At or past the scene's
    /// length it ends, and everybody is let go.
    pub const fn hold_at(&mut self, seconds: f32) {
        self.clock = seconds;
        self.paused = true;
    }

    /// Seconds into the scene.
    #[must_use]
    pub const fn time(&self) -> f32 {
        self.clock
    }

    /// The scene as planned, once it plays.
    #[must_use]
    pub fn staged(&self) -> Option<&Staged> {
        match &self.phase {
            Phase::Playing(playing) => Some(&playing.staged),
            _ => None,
        }
    }

    /// Whether it is playing.
    #[must_use]
    pub const fn playing(&self) -> bool {
        matches!(self.phase, Phase::Playing(_))
    }

    /// Whether it is over, ended, stopped or failed.
    #[must_use]
    pub const fn over(&self) -> bool {
        matches!(self.phase, Phase::Over)
    }
}

/// The systems that advance playing scenes, running after everyday drivers
/// ([`DrivePeople::Write`](ashlar_people_bevy::DrivePeople::Write)) and before drives are applied
/// ([`DrivePeople::Apply`](ashlar_people_bevy::DrivePeople::Apply)). Scene startup and claim
/// acquisition run earlier in [`DrivePeople::Claim`](ashlar_people_bevy::DrivePeople::Claim) so
/// starting scenes claim their actors before everyday drivers run, while ending scenes write their
/// final frame cleanly before everyday drivers resume on the following frame.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlayScenes;

/// Loads scenes and plays every [`ScenePlay`] on the people cast in it, with `S` the
/// game's [`SceneStage`]. The game adds
/// [`AshlarPeoplePlugin`](ashlar_people_bevy::AshlarPeoplePlugin) too, or at least
/// [`DrivePlugin`](ashlar_people_bevy::DrivePlugin), which applies the drives.
pub struct ScenePlugin<S: SceneStage = OpenGround> {
    stage: std::marker::PhantomData<fn() -> S>,
}

impl<S: SceneStage> Default for ScenePlugin<S> {
    fn default() -> Self {
        Self {
            stage: std::marker::PhantomData,
        }
    }
}

impl<S: SceneStage> Plugin for ScenePlugin<S> {
    fn build(&self, app: &mut App) {
        app.init_asset::<SceneAsset>()
            .init_asset_loader::<SceneLoader>()
            .init_resource::<SceneView>()
            .add_message::<SceneEvent>()
            .configure_sets(
                Update,
                PlayScenes
                    .after(ashlar_people_bevy::DrivePeople::Write)
                    .before(ashlar_people_bevy::DrivePeople::Apply),
            )
            .add_systems(
                Update,
                play::start_scenes::<S>.in_set(ashlar_people_bevy::DrivePeople::Claim),
            )
            .add_systems(Update, play::play_scenes::<S>.in_set(PlayScenes))
            .add_systems(
                PostUpdate,
                camera::drive_scene_cameras.before(bevy::transform::TransformSystems::Propagate),
            );
    }
}
