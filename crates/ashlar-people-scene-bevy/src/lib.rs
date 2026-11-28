//! The Bevy side of staged scenes: loads scripts, preloads close-up heads while waiting,
//! claims actors deterministically inside [`ashlar_people_bevy::DrivePeople::Claim`] (strictly before
//! everyday life drivers), plays them in [`PlayScenes`], and frames the highest-priority active scene camera.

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

/// Reads `.scene.ron` files, and checks that everything a script names is valid.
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
    /// The script fails validation.
    #[error("the scene's script does not hold together: {0}")]
    Script(#[from] ashlar_people_scene::ScriptError),
}

/// The game's world as a scene asks it: ground heights, navigation paths, and camera
/// line-of-sight occlusion raycasts.
pub trait SceneStage: Resource {
    /// Planar ground at world `[x, z]`.
    fn ground(&self, at: Vec2) -> Ground {
        let _ = at;
        Ground::Level
    }

    /// 3D floor-aware ground at `at`. Defaults to [`ground`](Self::ground).
    fn ground_3d(&self, at: Vec3) -> Ground {
        self.ground(at.xz())
    }

    /// The points a walk from `from` to `to` goes through, both ends included.
    fn path(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        vec![from, to]
    }

    /// Optional camera occlusion raycast from `from` (target) to `to` (eye).
    /// Returns `Some(t)` in `(0.0..1.0)` at the closest blocking wall, or `None` if clear.
    fn raycast_occlusion(&self, from: Vec3, to: Vec3) -> Option<f32> {
        let _ = (from, to);
        None
    }
}

/// Level ground, straight ways, and no occluders.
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

    fn raycast_occlusion(&self, from: Vec3, to: Vec3) -> Option<f32> {
        self.0.raycast_occlusion(from, to)
    }
}

/// What happened in a scene.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Happening {
    /// It started: everybody cast is claimed and the plan is made.
    Started,
    /// A cue of the script came: a line, interact, choice, named cue, point reached, or shot.
    Cue(Cue),
    /// The player selected an option for a branching dialogue [`Cue::Choice`].
    Chosen {
        /// Choice identifier.
        id: String,
        /// Zero-based selected option index.
        option: usize,
    },
    /// Somebody stronger took a role's person over, and the scene let them go.
    Lost(String),
    /// It was skipped to its end.
    Skipped,
    /// It was stopped, or lost a role it could not go on without.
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

/// The camera the highest-priority active scene wants this frame, or `None` while no scene
/// with shots plays.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneView(pub Option<View>);

/// A scene to play, on an entity of its own.
#[derive(Component, Debug)]
pub struct ScenePlay {
    /// The script.
    pub script: Handle<SceneAsset>,
    /// Who plays each role, by the role's name.
    pub cast: BTreeMap<String, Entity>,
    /// Heads for close-ups, by role: preloaded during `Waiting` so they are ready on frame 1.
    pub close_ups: BTreeMap<String, String>,
    /// The name the scene claims its people by.
    pub claim: Cow<'static, str>,
    /// How strongly.
    pub priority: i32,
    pub(crate) clock: f32,
    pub(crate) paused: bool,
    pub(crate) asked: Option<Asked>,
    pub(crate) choices: Vec<(String, usize)>,
    pub(crate) preloaded_heads: BTreeMap<String, Handle<HeadAsset>>,
    pub(crate) phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Asked {
    Skip,
    Stop,
}

#[derive(Debug)]
pub(crate) enum Phase {
    Waiting(f32),
    Playing(Box<play::Playing>),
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
            choices: Vec::new(),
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

    /// Draws `role` with the close-up head at `path` while the scene plays (preloaded during
    /// waiting to avoid mid-cutscene pop-in).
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

    /// Records the player's choice for a branching dialogue [`Cue::Choice`] and resumes playback.
    pub fn choose(&mut self, id: impl Into<String>, option: usize) {
        self.choices.push((id.into(), option));
        self.paused = false;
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

    /// Puts the clock at `seconds` and stops it there, for a still.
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
/// game's [`SceneStage`].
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
