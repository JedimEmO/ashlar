//! Breaking a spawned building's fracturable elements into the shards the
//! content step cut.
//!
//! A cooked file carries the shards of every fracturable element
//! (`ashlar::CookedFracture`), cut offline by the kernel: no CSG runs in a
//! game. [`AshlarPlugin`](crate::baked::AshlarPlugin) resolves their meshes and
//! materials when the building first spawns, beside the intact pieces, and
//! lists the breakable elements of each placement on the root as
//! [`AshlarBreakables`].
//!
//! An [`AshlarBreak`] swaps an element's intact pieces, at every level, for
//! its shards in one frame: one [`AshlarShard`] entity under the root per
//! shard, its batches as children. No mesh and no material is made at the
//! break. [`AshlarBroken`] then names the shards, which is a game's cue to put
//! a physics body on each and to take away the collider it built from the
//! element's static proxy.
//!
//! ```no_run
//! use ashlar_bevy::prelude::{AshlarBreak, AshlarBreakables};
//! use bevy::prelude::*;
//!
//! fn break_everything(
//!     buildings: Query<(Entity, &AshlarBreakables)>,
//!     mut breaks: MessageWriter<AshlarBreak>,
//! ) {
//!     for (building, breakables) in &buildings {
//!         for element in &breakables.intact {
//!             breaks.write(AshlarBreak { building, element: element.clone() });
//!         }
//!     }
//! }
//! ```
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use bevy::{camera::primitives::Aabb, ecs::entity_disabling::Disabled, prelude::*};

use crate::{
    baked::{AshlarBuilding, AshlarCache, AshlarPiece},
    joints::AshlarNode,
};

/// Ask a spawned building to break one element of one placement.
#[derive(Message, Clone, Debug)]
pub struct AshlarBreak {
    /// The building root.
    pub building: Entity,
    /// `"<instance>/<element>"`, as [`AshlarBreakables::intact`] lists it.
    pub element: String,
}

/// Sent when a break has swapped an element's intact pieces for its shards.
#[derive(Message, Clone, Debug)]
pub struct AshlarBroken {
    /// The building root.
    pub building: Entity,
    /// `"<instance>/<element>"`.
    pub element: String,
    /// The [`AshlarShard`] entities, in cell order.
    pub shards: Vec<Entity>,
}

/// One shard of a broken element, on its own entity under the building root,
/// its batches as children.
///
/// Its `Transform` puts its origin at the shard's centroid, so a physics body
/// on it turns about its centre of mass.
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility, AshlarNode)]
pub struct AshlarShard {
    /// `"<instance>/<element>"`.
    pub element: String,
    /// Which shard of the element, in cell order.
    pub index: u32,
    /// Cubic metres. A game multiplies by a density for a mass: oak is about
    /// 700 kg/m³, stone about 2,400.
    pub volume: f32,
    /// The convex hull's points about the centroid, for a physics crate's
    /// convex collider. Shared between every spawn of one cooked asset.
    pub hull: Arc<[Vec3]>,
}

/// On the building root: the breakable elements of its placements, by
/// `"<instance>/<element>"`.
#[derive(Component, Clone, Debug, Default)]
pub struct AshlarBreakables {
    /// Elements still standing whole.
    pub intact: BTreeSet<String>,
    /// Elements already broken.
    pub broken: BTreeSet<String>,
}

/// One batch of a shard, resolved when the building first spawns.
pub(crate) type BatchSpawn = (
    Handle<Mesh>,
    crate::MaterialHandle,
    AshlarPiece,
    Option<Aabb>,
);

/// One shard, resolved when the building first spawns.
#[derive(Clone)]
pub(crate) struct ShardSpawn {
    pub(crate) transform: Transform,
    pub(crate) shard: AshlarShard,
    pub(crate) batches: Vec<BatchSpawn>,
}

/// Every breakable element of a cooked asset, by `"<instance>/<element>"`.
pub(crate) type Breakables = BTreeMap<String, Vec<ShardSpawn>>;

/// Swaps the intact pieces of each element an [`AshlarBreak`] names for its
/// shards.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
pub(crate) fn break_elements(
    mut commands: Commands,
    mut requests: MessageReader<AshlarBreak>,
    mut roots: Query<(&AshlarBuilding, &mut AshlarBreakables, Option<&Children>)>,
    pieces: Query<&AshlarPiece, Allow<Disabled>>,
    cache: Res<AshlarCache>,
    mut broken: MessageWriter<AshlarBroken>,
) {
    for request in requests.read() {
        let Ok((asset, mut breakables, children)) = roots.get_mut(request.building) else {
            tracing::warn!(
                "breaking {}: {:?} is not a spawned building",
                request.element,
                request.building
            );
            continue;
        };
        if !breakables.intact.contains(&request.element) {
            let why = if breakables.broken.contains(&request.element) {
                "it is already broken"
            } else {
                "the building has no breakable element of that id"
            };
            tracing::warn!("breaking {}: {why}", request.element);
            continue;
        }
        let Some(shards) =
            cache.shards(asset.building.id(), asset.materials.id(), &request.element)
        else {
            tracing::warn!(
                "breaking {}: its shards are not resolved; the building is respawning",
                request.element
            );
            continue;
        };
        for &child in children.into_iter().flatten() {
            if pieces
                .get(child)
                .is_ok_and(|piece| piece.label == request.element)
            {
                commands.entity(child).despawn();
            }
        }
        let mut spawned = Vec::with_capacity(shards.len());
        for spawn in shards {
            let mut shard = commands.spawn((
                spawn.shard.clone(),
                spawn.transform,
                ChildOf(request.building),
            ));
            shard.with_children(|parent| {
                for (mesh, material, piece, aabb) in &spawn.batches {
                    let mut child =
                        parent.spawn((Mesh3d(mesh.clone()), Transform::IDENTITY, piece.clone()));
                    material.insert(&mut child);
                    if let Some(aabb) = aabb {
                        child.insert(*aabb);
                    }
                }
            });
            spawned.push(shard.id());
        }
        breakables.intact.remove(&request.element);
        breakables.broken.insert(request.element.clone());
        broken.write(AshlarBroken {
            building: request.building,
            element: request.element.clone(),
            shards: spawned,
        });
    }
}
