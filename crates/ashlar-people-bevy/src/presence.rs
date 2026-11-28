//! Presence by 3D distance: a world can have many more people in it than are spawned.
//!
//! A person far from the active camera, or one nobody has seen for a while, holds nothing:
//! no skeleton, no parts, no close-up head, and no meshes/maps/clips. Put a [`PersonNear`]
//! on their root in place of a [`PersonFile`].

use std::collections::HashSet;

use bevy::{asset::AssetPath, prelude::*};

use crate::{
    AshlarPerson, CloseUp, PersonAnimation, PersonClips, PersonDrive, PersonLevel, Posed,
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
    /// A person seen within this many metres (3D) of the active camera is asked for.
    pub within: f32,
    /// One past this many metres (3D) is taken away. The gap prevents edge thrashing.
    pub beyond: f32,
    /// One not seen for this many seconds is taken away too: indoors, asleep, away.
    pub unseen_for: f32,
    /// At most this many people are asked for in a frame, and at most this many spawned.
    pub per_frame: usize,
}

impl Default for PresenceSettings {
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

/// Where people are seen from: the active [`PeopleView`] camera (or headless `PeopleView`
/// without a `Camera` component in tests), or the first active 3D camera.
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
    // With no active camera at all, everybody is near.
    let from = eye(&marked, &any);
    let mut calls = settings.per_frame;
    for (entity, mut near, drive, called, failed, wearing, outfit, recipe) in &mut people {
        // Full 3D distance so multi-storey towers/decks don't spawn people vertically far away.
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
/// on it. Deduplicates entities and uses `try_despawn` so parent/child overlap cannot panic,
/// and evicts [`CloseUp`] so unloaded people drop close-up head assets too.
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
            CloseUp,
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
        ),
    )>();
}

/// The people [`spawn_bodies`](crate::dress::spawn_bodies) may spawn this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpawnBudget(pub(crate) usize);

impl SpawnBudget {
    pub(crate) fn of(settings: Option<&PresenceSettings>) -> Self {
        Self(settings.map_or(usize::MAX, |settings| settings.per_frame))
    }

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
