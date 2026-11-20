//! Loose things: the books, cups and chests a building places by reference.
//!
//! A content step can leave a thing out of a building's merged pieces and list
//! it instead as an [`ashlar::ThingRef`]: an id, the thing's own cooked file, a
//! pose, a room and a look. Every house that places the same variant of a book
//! names the same file, so Bevy draws all of them from one mesh and one
//! material, which it batches into one draw.
//!
//! [`AshlarPlugin`](crate::baked::AshlarPlugin) loads each distinct file a
//! building names along with the building. When the building spawns, it adds
//! one child per reference: an [`AshlarBuilding`](crate::baked::AshlarBuilding)
//! of its own on the thing's file and the building's library, placed at the
//! reference's pose, carrying [`AshlarThing`], a [`Name`] that is its id, and
//! [`AshlarInstanceOverrides`] from its look. The child spawns its own pieces,
//! joints and colliders the next frame, as any cooked asset does, from the
//! template every placement of that file shares. The building root lists its
//! things in [`AshlarThings`] and sends one [`AshlarThingSpawned`] per thing.
//!
//! The library has no word for "takeable". A game that lets a player take a
//! book despawns the thing's entity; one that moves a cup changes its
//! [`Transform`], and its [`AshlarThing::room`] when it crosses into another
//! room. A thing's collision proxies are on its own root
//! ([`AshlarColliders`](crate::baked::AshlarColliders)), placed by its
//! [`GlobalTransform`], so they go and move with it.
//!
//! # Streaming
//!
//! A chunk that streams out despawns its buildings and their things with them.
//! When it streams back in, every thing is spawned again and
//! [`AshlarThingSpawned`] is sent again. A game remembers what it took or moved
//! by the thing's id and applies it in a system after [`AshlarSystems::Spawn`]
//! in `Update`. A thing despawned there never gets pieces at all, because its
//! own file is spawned the next time the spawn system runs.
//!
//! ```no_run
//! use std::collections::HashSet;
//!
//! use ashlar_bevy::prelude::*;
//! use bevy::prelude::*;
//!
//! #[derive(Resource, Default)]
//! struct Taken(HashSet<String>);
//!
//! fn forget_taken(
//!     mut commands: Commands,
//!     mut spawned: MessageReader<AshlarThingSpawned>,
//!     things: Query<&AshlarThing>,
//!     taken: Res<Taken>,
//! ) {
//!     for message in spawned.read() {
//!         if things.get(message.thing).is_ok_and(|thing| taken.0.contains(&thing.id)) {
//!             commands.entity(message.thing).despawn();
//!         }
//!     }
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, AshlarPlugin::default()))
//!     .init_resource::<Taken>()
//!     .add_systems(Update, forget_taken.after(AshlarSystems::Spawn))
//!     .run();
//! ```
//!
//! # Culling, shadows and weathering
//!
//! The portal culler files a thing's pieces under its room in the building it
//! stands in, whatever zone its own file gave them, and hides and lends them
//! to the lights exactly as it does the building's own room pieces: a thing in
//! a room no camera sees is not drawn, and still casts where a light needs it.
//! A thing with no room is never hidden by the culler. Its pieces are tagged
//! from its room's floor for the surface shader's height gradient, so a loose
//! cup and a merged plate on one table weather alike.
//!
//! # Reach
//!
//! A thing's file carries its own level bands, cooked from its class: a book
//! changes level at 3 m and is gone at 20 m. [`AshlarPlugin::thing_reach`]
//! multiplies every loose thing's bands, so a phone can draw clutter nearer
//! than a desktop. A far-ring root ([`AshlarSpawnBeyond`]) skips every
//! reference whose reach, so scaled, ends before its distance, and hands its
//! distance on to the things it does spawn.
//!
//! [`AshlarPlugin::thing_reach`]: crate::baked::AshlarPlugin::thing_reach
//! [`AshlarSpawnBeyond`]: crate::baked::AshlarSpawnBeyond
use std::collections::BTreeMap;

use bevy::{camera::visibility::VisibilityRange, prelude::*};

use crate::anti_tiling::AshlarInstanceOverrides;
use crate::baked::BakedBuildingAsset;

/// On a loose thing's root: who it is. The root is a child of its building's
/// root and an [`AshlarBuilding`](crate::baked::AshlarBuilding) of its own on
/// the thing's file, so it spawns, levels, collides and moves its joints as
/// any cooked asset does.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct AshlarThing {
    /// Its stable id within the building, as the content step named it:
    /// `s1-bed-1-chest-0/lid-top/chest-top#0`.
    pub id: String,
    /// What it is: `book`, `cup`, `chest`.
    pub kind: String,
    /// Its class: `furniture`, `small`, `tiny`.
    pub class: String,
    /// Free tags from its file's metadata: `paper`, `tableware`.
    pub tags: Vec<String>,
    /// The room of its building it is culled with, or `None` outdoors. Change
    /// it when the game moves the thing into another room; the culler files
    /// the thing again on the next frame.
    pub room: Option<String>,
}

/// On a building root: its loose things by id, as spawned. A game that
/// despawns one may leave its entity here, so check the entity before use.
#[derive(Component, Clone, Debug, Default)]
pub struct AshlarThings(pub BTreeMap<String, Entity>);

/// On the root of a thing's file once it has spawned: the sockets its file
/// cooks with surfaces, each with its id and its pose in the thing's frame.
/// What a game reads to put something on a chest's lid or in a shelf.
#[derive(Component, Clone, Debug, Default)]
pub struct AshlarThingSockets(pub Vec<(String, Transform, ashlar::SocketSurface)>);

/// Sent once per loose thing when its building spawns it, from the system in
/// [`AshlarSystems::Spawn`]. A game that took or moved the thing earlier
/// applies that in a system ordered after the set; a despawn there means the
/// thing's pieces never spawn.
#[derive(Message, Clone, Copy, Debug)]
pub struct AshlarThingSpawned {
    /// The building root that placed it.
    pub building: Entity,
    /// The thing's own root, carrying [`AshlarThing`].
    pub thing: Entity,
}

/// The plugin's system sets a game orders against.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AshlarSystems {
    /// Where cooked assets are spawned and loose things are added to their
    /// buildings, in `Update`.
    Spawn,
}

/// What every loose thing's level bands are multiplied by; set from
/// [`AshlarPlugin::thing_reach`](crate::baked::AshlarPlugin::thing_reach).
/// Read when a thing spawns, so a change reaches the things spawned after it.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct AshlarThingReach(pub f32);

impl Default for AshlarThingReach {
    fn default() -> Self {
        Self(1.0)
    }
}

/// One loose thing a building spawns, resolved with its building's template.
#[derive(Clone, Debug)]
pub(crate) struct ThingSpawn {
    pub(crate) building: Handle<BakedBuildingAsset>,
    pub(crate) transform: Transform,
    pub(crate) thing: AshlarThing,
    pub(crate) look: AshlarInstanceOverrides,
    /// The farthest its file draws, metres, before [`AshlarThingReach`].
    pub(crate) reach: f32,
}

impl ThingSpawn {
    pub(crate) fn new(reference: &ashlar::ThingRef, building: Handle<BakedBuildingAsset>) -> Self {
        Self {
            building,
            transform: Transform {
                translation: reference.pose.translation.as_vec3(),
                rotation: reference.pose.rotation.as_quat(),
                ..default()
            },
            thing: AshlarThing {
                id: reference.id.clone(),
                kind: reference.kind.clone(),
                class: reference.class.clone(),
                tags: reference.tags.clone(),
                room: reference.room.clone(),
            },
            look: overrides(&reference.look),
            reach: reference.reach,
        }
    }
}

/// A thing's look as the overrides its pieces' `MeshTag` carries: its tint,
/// its wear, no wetness and the low three bits of its seed.
#[must_use]
pub fn overrides(look: &ashlar::ThingLook) -> AshlarInstanceOverrides {
    AshlarInstanceOverrides {
        tint: look.tint,
        wear: look.wear,
        wetness: 0.0,
        seed: look.seed & 7,
    }
}

/// `range` with every distance multiplied by `factor`. An open end stays open.
#[must_use]
pub fn scaled(range: &VisibilityRange, factor: f32) -> VisibilityRange {
    let scale = |distance: f32| {
        if distance >= f32::MAX {
            distance
        } else {
            distance * factor
        }
    };
    VisibilityRange {
        start_margin: scale(range.start_margin.start)..scale(range.start_margin.end),
        end_margin: scale(range.end_margin.start)..scale(range.end_margin.end),
        use_aabb: range.use_aabb,
    }
}

/// The sockets with surfaces of a thing's cooked file, in the thing's frame.
pub(crate) fn sockets(cooked: &ashlar::CookedBuilding) -> Option<AshlarThingSockets> {
    if cooked.thing.is_none() || cooked.sockets.is_empty() {
        return None;
    }
    Some(AshlarThingSockets(
        cooked
            .sockets
            .iter()
            .map(|socket| {
                let transform = Transform {
                    translation: socket.pose.translation.as_vec3(),
                    rotation: socket.pose.rotation.as_quat(),
                    ..default()
                };
                (socket.id.clone(), transform, socket.surface.clone())
            })
            .collect(),
    ))
}
