//! Presence by distance: a world can have many more people in it than are spawned.
//!
//! A person far from the camera, or one nobody has seen for a while, need hold nothing:
//! no skeleton, no parts, and no meshes, maps or clips but what somebody nearer holds of
//! the same files. Put a [`PersonNear`] on their root in place of a [`PersonFile`]. Their
//! driver goes on writing their [`PersonDrive`] wherever they are, spawned or not, and the
//! library asks for their recipe once they are within
//! [`PresenceSettings::within`] of the camera people are seen from and seen, and takes them
//! away again once they are past [`PresenceSettings::beyond`] or have not been seen for
//! [`PresenceSettings::unseen_for`] seconds. It asks for a few people a frame at most, and
//! spawns a few at most, so a crowd coming into range does not come in one frame.
//!
//! The distance is the straight one from the camera, as the levels of detail measure it,
//! so a camera high above a street spawns no more people than it draws larger than a few
//! pixels. Whether somebody on another floor is spawned is their driver's `seen`, not
//! the distance: a floor is a few metres.
//!
//! Where somebody is, and whether they are seen, is the driver's to say. The library
//! knows no plan of a day.
//!
//! What they wear is kept while they are away: one whose [`Outfit`] was changed in play
//! comes back in it, by the paths of its garments. What the game put on their root stays,
//! a [`CloseUp`](crate::CloseUp) among it, and is drawn again when they come back.

use std::collections::HashSet;

use bevy::{asset::AssetPath, prelude::*};

use crate::{
    AshlarPerson, PersonAnimation, PersonClips, PersonDrive, PersonLevel, Posed,
    dress::{
        Dressing, FromRecipe, Outfit, PersonBody, PersonFailed, PersonFile, PersonHead,
        PersonMotionBank, PersonSpawned, Wearing,
    },
    drive::DrivePeople,
    levels::PeopleView,
};

/// How near somebody is spawned, and how many come in a frame.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct PresenceSettings {
    /// A person seen within this many metres of the camera is asked for.
    pub within: f32,
    /// One past this many is taken away. The gap keeps a person at the edge from coming
    /// and going.
    pub beyond: f32,
    /// One not seen for this many seconds is taken away too: indoors, asleep, away.
    pub unseen_for: f32,
    /// At most this many people are asked for in a frame, and at most this many spawned.
    pub per_frame: usize,
}

impl Default for PresenceSettings {
    /// Asked for within 80 m and taken away past 90 m, where a person at 1080 pixels high
    /// is a little over twenty pixels tall; away after ten seconds unseen; two a frame.
    fn default() -> Self {
        Self {
            within: 80.0,
            beyond: 90.0,
            unseen_for: 10.0,
            per_frame: 2,
        }
    }
}

/// A person who is spawned only while they are near and seen, from the recipe at
/// `recipe`. Their driver writes their [`PersonDrive`] all along.
#[derive(Component, Clone, Debug)]
#[require(PersonDrive, Transform, Visibility)]
pub struct PersonNear {
    /// Their recipe, asked for while they are near.
    pub recipe: AssetPath<'static>,
    /// Whether they are near now.
    near: bool,
    /// Seconds since they were last seen.
    unseen: f32,
    /// What they wore when they were last taken away, when it was not their recipe's.
    outfit: Option<Vec<AssetPath<'static>>>,
}

impl PersonNear {
    /// A person whose recipe is at `recipe`, not near until the library has looked.
    #[must_use]
    pub fn new(recipe: impl Into<AssetPath<'static>>) -> Self {
        Self {
            recipe: recipe.into(),
            near: false,
            unseen: 0.0,
            outfit: None,
        }
    }

    /// Whether they are near and seen, and so are, or are on their way to being, spawned.
    #[must_use]
    pub const fn is_near(&self) -> bool {
        self.near
    }

    /// What they come back in, when it is not their recipe's: the garments' paths.
    pub(crate) fn take_outfit(&mut self) -> Option<Vec<AssetPath<'static>>> {
        self.outfit.take()
    }
}

/// The systems that ask for people near and take people away, in `Update`, after the
/// drivers write and before a recipe is read.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PresencePeople;

/// Asks for and takes away every [`PersonNear`]. [`crate::AshlarPeoplePlugin`] adds it.
#[derive(Default)]
pub struct PresencePlugin;

impl Plugin for PresencePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PresenceSettings>()
            .configure_sets(
                Update,
                PresencePeople
                    .after(DrivePeople::Write)
                    .before(crate::dress::read_recipes),
            )
            .add_systems(Update, call_near.in_set(PresencePeople));
    }
}

/// Where people are seen from: the active [`PeopleView`], or one with no camera, a test's;
/// failing that the first active 3D camera.
fn eye(
    marked: &Query<(&GlobalTransform, Option<&Camera>), With<PeopleView>>,
    any: &Query<(&GlobalTransform, &Camera), With<Camera3d>>,
) -> Option<Vec3> {
    marked
        .iter()
        .find(|(_, camera)| camera.is_none_or(|c| c.is_active))
        .map(|(tf, _)| tf.translation())
        .or_else(|| {
            any.iter()
                .find(|(_, camera)| camera.is_active)
                .map(|(eye, _)| eye.translation())
        })
}

/// Asks for the recipe of everybody near and seen, a few a frame, and takes away
/// everybody spawned who is far or has not been seen for a while.
#[allow(
    clippy::type_complexity,
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
fn call_near(
    mut commands: Commands,
    time: Res<Time>,
    settings: Res<PresenceSettings>,
    server: Res<AssetServer>,
    (marked, any): (
        Query<(&GlobalTransform, Option<&Camera>), With<PeopleView>>,
        Query<(&GlobalTransform, &Camera), With<Camera3d>>,
    ),
    mut people: Query<(
        Entity,
        &mut PersonNear,
        &PersonDrive,
        Has<PersonFile>,
        Has<PersonFailed>,
        Option<&Wearing>,
        Option<&Outfit>,
        Option<&FromRecipe>,
    )>,
    recipes: Res<Assets<crate::PersonAsset>>,
) {
    // With no camera at all, everybody is near.
    let from = eye(&marked, &any);
    let mut calls = settings.per_frame;
    for (entity, mut near, drive, called, failed, wearing, outfit, recipe) in &mut people {
        let distance = from.map_or(0.0, |from| from.distance(drive.at));
        if drive.seen {
            near.unseen = 0.0;
        } else {
            near.unseen += time.delta_secs();
        }
        let now = if near.near {
            distance < settings.beyond && near.unseen <= settings.unseen_for
        } else {
            distance < settings.within && drive.seen
        };
        if near.near != now {
            near.near = now;
        }
        if now && !called && !failed && calls > 0 {
            calls -= 1;
            commands
                .entity(entity)
                .try_insert(PersonFile(server.load(near.recipe.clone())));
        } else if !now && (called || failed) {
            // Their outfit is kept when it is not their recipe's.
            let theirs = recipe
                .and_then(|recipe| recipes.get(recipe.0))
                .map(|recipe| &recipe.garments);
            if let Some(outfit) = outfit
                && theirs.is_none_or(|theirs| *theirs != outfit.0)
            {
                near.outfit = outfit
                    .0
                    .iter()
                    .map(|garment| garment.path().cloned())
                    .collect();
            }
            take_away(&mut commands, entity, wearing);
        }
    }
}

/// Takes a spawned person away, leaving their root with what the game and their driver put
/// on it. A part that is in two of their lists, or already gone with its parent, is
/// despawned once and without complaint.
fn take_away(commands: &mut Commands, person: Entity, wearing: Option<&Wearing>) {
    let mut seen = HashSet::new();
    for spawned in wearing.into_iter().flat_map(Wearing::everything) {
        if seen.insert(spawned) {
            commands.entity(spawned).try_despawn();
        }
    }
    commands.entity(person).remove::<(
        (
            PersonFile,
            PersonBody,
            PersonHead,
            PersonMotionBank,
            Outfit,
            FromRecipe,
        ),
        (Wearing, PersonSpawned, PersonFailed, Dressing),
        (
            AshlarPerson,
            PersonClips,
            PersonAnimation,
            PersonLevel,
            Posed,
            crate::PersonRig,
            crate::PersonFeet,
            crate::Unposed,
            crate::PoseMemory,
        ),
    )>();
}

/// The people [`spawn_bodies`](crate::dress::spawn_bodies) may spawn this frame: as many as
/// it likes of those who are not [`PersonNear`], and [`PresenceSettings::per_frame`] of
/// those who are.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpawnBudget(pub(crate) usize);

impl SpawnBudget {
    /// The budget for a frame.
    pub(crate) fn of(settings: Option<&PresenceSettings>) -> Self {
        Self(settings.map_or(usize::MAX, |settings| settings.per_frame))
    }

    /// Whether one more who is near may come in, taking it from the budget.
    pub(crate) fn take(&mut self, near: bool) -> bool {
        if !near {
            return true;
        }
        if self.0 == 0 {
            return false;
        }
        self.0 -= 1;
        true
    }
}
