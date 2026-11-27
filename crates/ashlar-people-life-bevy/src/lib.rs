//! The Bevy side of a planned day: people who live in a village and go about it.
//!
//! `ashlar-people-life` plans each resident's day ahead and reads it back at any
//! moment. This crate puts that on screen. The game loads a village with
//! [`VillageAsset`], makes a [`Life`] of it and puts it in [`VillageLife`], and spawns
//! each resident's cooked person with a [`Villager`] on the root. Each frame
//! [`LifePlugin`] reads every villager's moment and writes their
//! [`PersonDrive`](ashlar_people_bevy::PersonDrive): where they are, the clip for what
//! they are doing, a crossfade when that changes, whose turn it is to speak.
//!
//! The plan knows nothing of the player. The driver lays a little on top: a walker
//! stops for anybody in [`Presence`] who stands in their way, and catches up after,
//! and a head turns to the eyes in it.
//!
//! A villager who is not spawned, because the game spawns people only near
//! ([`PersonNear`](ashlar_people_bevy::PersonNear)), has where they are, which way they
//! face and whether they are seen written all the same, and nothing else.
//!
//! A villager something else has [claimed](ashlar_people_bevy::Claims) is taken out of
//! their plan where they stand, with [`Life::take`], and given back to it when the
//! claim is released, with [`Life::give_back`]. They walk from where they were left to
//! where their plan has them.
//!
//! Two small plugins are opt-in: [`OpenDoorsPlugin`] opens the doors and gates people
//! walk up to, and [`CarryToolsPlugin`] puts the tool of a villager's work in their
//! hands.
//!
//! What the game keeps for itself: which files it loads, how high the ground is
//! ([`Footing`]), the clock ([`LifeClock`]), and any rule that sends people home.

mod doors;
mod drive;
mod tools;
mod village;

/// Places, routines and a day planned ahead: the model this crate drives people by.
pub use ashlar_people_life as life;
use ashlar_people_life::{Activity, Life, Voice};
use bevy::prelude::*;
pub use doors::OpenDoorsPlugin;
pub use drive::{Bracket, GRASP, LIFE, Played, Villager, brackets_for, clips_for};
pub use tools::{CarryToolsPlugin, Grip, in_hands, on_the_way};
pub use village::{VILLAGE_EXTENSION, VillageAsset, VillageLoadError, VillageLoader};

/// The village whose people are driven by their plans, once the game has made its
/// [`Life`]. Nobody is driven while it is `None`.
#[derive(Resource, Default)]
pub struct VillageLife(pub Option<Life>);

/// The village's clock, which the game keeps: the day and the hour.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct LifeClock {
    /// The day, the first being 1, and the hour, or `None` while the game keeps no
    /// clock. Nobody is driven without one.
    pub now: Option<(u32, f32)>,
    /// Whether the clock is running. A walker who stopped makes up the time only while
    /// it does: a stopped clock, or one a key has just moved, is none to catch up in.
    pub running: bool,
}

/// Who people react to, which the game says each frame: the player, in most games.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Presence {
    /// Feet a walker stops for when they stand in the way.
    pub feet: Vec<Vec3>,
    /// Eyes a head turns to when they are near.
    pub eyes: Option<Vec3>,
}

/// How high the ground is where a plan puts somebody: the game's own knowledge of its
/// world, which the driver asks.
///
/// The game implements it on a resource of its own, and names that resource in
/// [`LifePlugin`]. Without the resource nobody is shown.
pub trait Footing: Resource {
    /// The height the feet of somebody doing `doing` at `at`, world `[x, z]`, stand at,
    /// or `None` where it is not known. A person is not shown where it is not.
    fn height(&self, at: Vec2, doing: Activity) -> Option<f32>;
}

/// Level ground at one height, for a game with nothing better.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct FlatGround(pub f32);

impl Footing for FlatGround {
    fn height(&self, _: Vec2, _: Activity) -> Option<f32> {
        Some(self.0)
    }
}

/// How villagers are driven: which clip goes with what, and how they give way.
#[derive(Resource, Clone, Debug)]
pub struct LifeSettings {
    /// The clips somebody can be in for what they are doing, the likeliest first. A
    /// villager plays the first they were cooked with, and `idle` when they have none.
    pub clips: fn(Activity, Voice) -> &'static [&'static str],
    /// The clips played once to open and close a stay at what they are doing, given
    /// whether they take up a tool for it, as [`Life::takes_tool`] says. A villager
    /// without one of them, or whose stay is too short for both, has neither.
    ///
    /// [`Life::takes_tool`]: ashlar_people_life::Life::takes_tool
    pub brackets: fn(Activity, bool) -> Bracket,
    /// The clip a villager runs in, when they have it.
    pub run: String,
    /// How much faster than their walk somebody goes before they are running.
    pub running: f32,
    /// Seconds over which a villager changes from one clip to the next.
    pub fade: f32,
    /// A walker stops for feet this near the ground just ahead of them, metres.
    pub way_clear: f32,
    /// How far ahead of their own feet that ground is, metres.
    pub way_ahead: f32,
    /// How much faster than their pace a walker who is behind their day walks: 0.15
    /// is fifteen hundredths faster.
    pub hurry: f32,
    /// How many seconds of a stay somebody who is behind gives up each second.
    pub cut_short: f32,
    /// Within this many metres a villager looks at the eyes in [`Presence`].
    pub notice_near: f32,
    /// Beyond this many they do not. In between, the look comes on by degrees.
    pub notice_far: f32,
}

impl Default for LifeSettings {
    fn default() -> Self {
        Self {
            clips: clips_for,
            brackets: brackets_for,
            run: "jog".to_owned(),
            running: 1.25,
            fade: 0.45,
            way_clear: 0.85,
            way_ahead: 0.7,
            hurry: 0.15,
            cut_short: 3.0,
            notice_near: 2.0,
            notice_far: 3.2,
        }
    }
}

/// Loads villages, and drives every [`Villager`] from their plan in
/// [`DrivePeople::Write`](ashlar_people_bevy::DrivePeople::Write).
///
/// `F` is the game's [`Footing`]. The game adds
/// [`AshlarPeoplePlugin`](ashlar_people_bevy::AshlarPeoplePlugin) too, which applies
/// the drives.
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
            .add_systems(
                Update,
                (
                    drive::learn_gait,
                    drive::drive_villagers::<F>,
                    drive::place_away::<F>,
                )
                    .chain()
                    .in_set(ashlar_people_bevy::DrivePeople::Write),
            );
    }
}
