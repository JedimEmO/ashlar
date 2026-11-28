//! The Bevy side of a planned day: people who live in a settlement and go about it.
//!
//! `ashlar-people-life` plans each resident's day ahead using data-driven [`ActivityId`]s
//! and [`ActivityTable`] definitions. This crate drives
//! them on screen inside [`DrivePeople::Write`](ashlar_people_bevy::DrivePeople::Write)
//! (strictly after [`DrivePeople::Claim`](ashlar_people_bevy::DrivePeople::Claim), so
//! staged scenes take over cleanly on the very same frame with zero fighting).

mod doors;
mod drive;
mod tools;
mod village;

/// Places, routines and a day planned ahead: the model this crate drives people by.
pub use ashlar_people_life as life;
use ashlar_people_life::{ActivityId, ActivityTable, Life, Voice, nav};
use bevy::prelude::*;
pub use doors::OpenDoorsPlugin;
pub use drive::{Bracket, GRASP, LIFE, Played, Villager, brackets_for_table, clips_for_table};
pub use tools::{CarryToolsPlugin, Grip, REACH_EASE, in_hands, on_the_way, reach_weight};
pub use village::{VILLAGE_EXTENSION, VillageAsset, VillageLoadError, VillageLoader};

/// System set containing [`LifePlugin`]'s systems inside
/// [`DrivePeople::Write`](ashlar_people_bevy::DrivePeople::Write).
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DriveLife;

/// The village whose people are driven by their plans, once the game has made its
/// [`Life`]. Nobody is driven while it is `None`.
#[derive(Resource, Default)]
pub struct VillageLife(pub Option<Life>);

/// The village's clock, which the game keeps: the day and the hour.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct LifeClock {
    /// The day, the first being 1, and the hour, or `None` while the game keeps no clock.
    pub now: Option<(u32, f32)>,
    /// Whether the clock is running.
    pub running: bool,
}

/// Who people react to, which the game says each frame: the player, in most games.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Presence {
    /// Feet a walker steers around or stops for when they stand in the way.
    pub feet: Vec<Vec3>,
    /// Eyes a head turns to when they are near.
    pub eyes: Option<Vec3>,
}

/// How high the ground is where a plan puts somebody: the game's own knowledge of its
/// world, which the driver asks.
pub trait Footing: Resource {
    /// Planar ground height for `doing` at world `[x, z]`, or `None` where not known.
    fn height(&self, at: Vec2, doing: &ActivityId) -> Option<f32>;

    /// 3D floor-aware ground height using optional vertical hint `at.y` and `storey`.
    /// Defaults to [`height`](Self::height).
    fn height_3d(&self, at: Vec3, storey: Option<i32>, doing: &ActivityId) -> Option<f32> {
        let _ = storey;
        self.height(at.xz(), doing)
    }
}

/// Level ground at one height, for a game with nothing better.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct FlatGround(pub f32);

impl Footing for FlatGround {
    fn height(&self, _: Vec2, _: &ActivityId) -> Option<f32> {
        Some(self.0)
    }
}

/// Adapter letting any [`nav::WorldStage`] Bevy resource serve as a [`Footing`].
#[derive(Resource, Clone, Debug)]
pub struct WorldFooting<W: nav::WorldStage + Resource>(pub W);

impl<W: nav::WorldStage + Resource> Footing for WorldFooting<W> {
    fn height(&self, at: Vec2, _: &ActivityId) -> Option<f32> {
        self.0.ground_3d(Vec3::new(at.x, 0.0, at.y)).height(0.0)
    }

    fn height_3d(&self, at: Vec3, _: Option<i32>, _: &ActivityId) -> Option<f32> {
        self.0.ground_3d(at).height(at.y)
    }
}

/// Optional game-provided clip resolver override (takes the settlement's [`ActivityTable`],
/// the current [`ActivityId`], and [`Voice`]).
pub type ClipsFn = fn(&ActivityTable, &ActivityId, Voice) -> Vec<String>;

/// Optional game-provided opening/closing bracket resolver override.
pub type BracketsFn = fn(&ActivityTable, &ActivityId, bool) -> Bracket;

/// How villagers are driven: clip selection, fades, local crowd avoidance, and gaze.
#[derive(Resource, Clone, Debug)]
pub struct LifeSettings {
    /// Optional custom clip resolver overriding [`ActivityTable`] lookup.
    pub clips: Option<ClipsFn>,
    /// Optional custom bracket resolver overriding [`ActivityTable`] lookup.
    pub brackets: Option<BracketsFn>,
    /// The clip a villager runs in, when they have it.
    pub run: String,
    /// How much faster than their walk somebody goes before they are running.
    pub running: f32,
    /// Seconds over which a villager changes from one clip to the next.
    pub fade: f32,
    /// A walker yields/stops for feet this near the ground just ahead of them, metres.
    pub way_clear: f32,
    /// How far ahead of their own feet that ground is, metres.
    pub way_ahead: f32,
    /// Personal radius used for local ORCA crowd steering, metres (`0.0` disables steering).
    pub avoid_radius: f32,
    /// The furthest crowd steering takes a walker to the side of their planned line,
    /// metres. The plan's ways say nothing of how wide a lane is, so this is kept well
    /// inside the room the station's corridors give either side of a walker's line.
    pub avoid_most: f32,
    /// ORCA crowd avoidance parameters.
    pub avoidance: nav::AvoidanceConfig,
    /// How much faster than their pace a walker who is behind their day walks.
    pub hurry: f32,
    /// How many seconds of a stay somebody who is behind gives up each second.
    pub cut_short: f32,
    /// Within this many metres a villager looks at the eyes in [`Presence`].
    pub notice_near: f32,
    /// Beyond this many they do not. In between, the look comes on by degrees.
    pub notice_far: f32,
}

impl LifeSettings {
    /// Resolves candidate animation clips for `doing` and `voice`, using the custom
    /// [`Self::clips`] override if set or falling back to [`clips_for_table`].
    #[must_use]
    pub fn clips_for(
        &self,
        table: &ActivityTable,
        doing: &ActivityId,
        voice: Voice,
    ) -> Vec<String> {
        match self.clips {
            Some(f) => f(table, doing, voice),
            None => clips_for_table(table, doing, voice),
        }
    }
}

impl Default for LifeSettings {
    fn default() -> Self {
        Self {
            clips: None,
            brackets: None,
            run: "jog".to_owned(),
            running: 1.25,
            fade: 0.45,
            way_clear: 0.85,
            way_ahead: 0.7,
            avoid_radius: 0.36,
            avoid_most: 0.25,
            avoidance: nav::AvoidanceConfig::default(),
            hurry: 0.15,
            cut_short: 3.0,
            notice_near: 2.0,
            notice_far: 3.2,
        }
    }
}

/// Loads villages, and drives every [`Villager`] from their plan in
/// [`DrivePeople::Write`](ashlar_people_bevy::DrivePeople::Write) (strictly after
/// [`DrivePeople::Claim`](ashlar_people_bevy::DrivePeople::Claim)).
pub struct LifePlugin<F: Footing = FlatGround> {
    /// How villagers are driven.
    pub settings: LifeSettings,
    footing: std::marker::PhantomData<fn() -> F>,
}

impl<F: Footing> LifePlugin<F> {
    /// The plugin, driving villagers by `settings`.
    #[must_use]
    pub fn new(settings: LifeSettings) -> Self {
        Self {
            settings,
            footing: std::marker::PhantomData,
        }
    }
}

impl<F: Footing> Default for LifePlugin<F> {
    fn default() -> Self {
        Self::new(LifeSettings::default())
    }
}

impl<F: Footing> Plugin for LifePlugin<F> {
    fn build(&self, app: &mut App) {
        app.init_asset::<VillageAsset>()
            .init_asset_loader::<VillageLoader>()
            .init_resource::<VillageLife>()
            .init_resource::<LifeClock>()
            .init_resource::<Presence>()
            .insert_resource(self.settings.clone())
            .configure_sets(
                Update,
                DriveLife
                    .in_set(ashlar_people_bevy::DrivePeople::Write)
                    .after(ashlar_people_bevy::DrivePeople::Claim),
            )
            .add_systems(
                Update,
                (
                    drive::learn_gait,
                    drive::drive_villagers::<F>,
                    drive::place_away::<F>,
                )
                    .chain()
                    .in_set(DriveLife),
            );
    }
}
