//! Taking loose things, and remembering what was taken across streaming.
//!
//! A loose thing is a root of its own under its building's root, carrying
//! [`AshlarThing`]. The library has no word for "takeable": the game decides,
//! and here it decides by kind, through [`TAKE`]. `E` on one despawns its
//! root, puts the item in the inventory and writes its key into [`Taken`]:
//! `"<structure>@<x>,<z>/<thing id>"`, the building's placement and the
//! thing's stable id.
//!
//! When a chunk streams out, its buildings and their things go with it. When
//! it streams back, the plugin spawns every thing again and says so with an
//! [`AshlarThingSpawned`]. [`forget_taken`] reads those after
//! [`AshlarSystems::Spawn`] and despawns each thing [`Taken`] holds, in the
//! frame its root appears, before its pieces exist.
//!
//! A chest's lid is the other half of a thing: `E` on a chest opens its lid
//! with its search panel, and [`shut_lid`] shuts the lid when the panel
//! closes.
use std::collections::HashSet;

use ashlar_bevy::prelude::{AshlarJoint, AshlarSystems, AshlarThing, AshlarThingSpawned};
use bevy::prelude::*;

use super::{Inventory, ItemId, Panel, PanelKind, PlaySet, Say, named, things::Placements};

/// What each kind of loose thing is as an item, by its [`AshlarThing::kind`].
/// A kind not here cannot be taken. A lantern is lit where it stands rather
/// than carried ([`devices`](super::devices)).
pub const TAKE: &[(&str, ItemId)] = &[
    ("book", "book"),
    ("cup", "cup"),
    ("bowl", "bowl"),
    ("plate", "plate"),
    ("jug", "jug"),
    ("tankard", "tankard"),
    ("loaf", "loaf"),
    ("cheese", "cheese"),
    ("bottle", "bottle"),
    ("crock", "crock"),
    ("kettle", "kettle"),
    ("bucket", "bucket"),
    ("candlestick", "candlestick"),
];

/// The item a loose thing of `kind` is, if it can be taken.
#[must_use]
pub fn takes(kind: &str) -> Option<ItemId> {
    TAKE.iter()
        .find(|(each, _)| *each == kind)
        .map(|(_, item)| *item)
}

/// The keys of every loose thing taken: `"<structure>@<x>,<z>/<thing id>"`.
/// The seventh resource a save would keep.
#[derive(Resource, Clone, Debug, Default)]
pub struct Taken(pub HashSet<String>);

/// `E` on a loose thing that can be taken: its root, its key and the item.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TakeThing {
    /// The thing's root.
    pub root: Entity,
    /// Its key in [`Taken`].
    pub key: String,
    /// What it becomes.
    pub item: ItemId,
}

/// The lid opened with the search panel, to shut when the panel closes.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenLid(pub Option<Entity>);

/// Registers the resources, [`take`], [`shut_lid`] and [`forget_taken`].
pub fn plugin(app: &mut App) {
    app.init_resource::<Taken>()
        .init_resource::<OpenLid>()
        .add_message::<TakeThing>()
        .add_message::<AshlarThingSpawned>()
        .add_systems(
            Update,
            (
                take.in_set(PlaySet::Act).after(super::target::act),
                shut_lid.in_set(PlaySet::Tick),
                forget_taken.after(AshlarSystems::Spawn),
            ),
        );
}

/// Where `entity` stands in the world, from the transforms up its parents.
///
/// A building root's `GlobalTransform` is not yet propagated in the frame it
/// spawns again, and a taken thing must be found in that frame, so the key is
/// taken from the transforms themselves.
#[must_use]
pub fn world_at(entity: Entity, transforms: &Query<(&Transform, Option<&ChildOf>)>) -> Vec3 {
    let mut at = Vec3::ZERO;
    let mut next = Some(entity);
    while let Some(each) = next {
        let Ok((transform, parent)) = transforms.get(each) else {
            break;
        };
        at = transform.transform_point(at);
        next = parent.map(ChildOf::parent);
    }
    at
}

/// The [`Taken`] key of the thing `id` under the building `building`.
#[must_use]
pub fn taken_key(
    building: Entity,
    id: &str,
    placements: &Placements,
    transforms: &Query<(&Transform, Option<&ChildOf>)>,
) -> Option<String> {
    let structure = placements.of(building)?.structure;
    let at = super::things::placement_key(&structure, world_at(building, transforms));
    Some(format!("{at}/{id}"))
}

/// Take each thing `E` asked for: despawn it, carry it and remember it.
pub fn take(
    mut asked: MessageReader<TakeThing>,
    mut commands: Commands,
    mut inventory: ResMut<Inventory>,
    mut taken: ResMut<Taken>,
    mut say: MessageWriter<Say>,
) {
    for thing in asked.read() {
        if !taken.0.insert(thing.key.clone()) {
            continue;
        }
        commands.entity(thing.root).despawn();
        inventory.0.add(thing.item, 1);
        say.write(Say(format!("Taken: {}.", named(thing.item, 1))));
    }
}

/// Despawn each thing spawned again whose key [`Taken`] holds.
pub fn forget_taken(
    mut spawned: MessageReader<AshlarThingSpawned>,
    things: Query<&AshlarThing>,
    placements: Placements,
    transforms: Query<(&Transform, Option<&ChildOf>)>,
    taken: Res<Taken>,
    mut commands: Commands,
) {
    for message in spawned.read() {
        let Ok(thing) = things.get(message.thing) else {
            continue;
        };
        let Some(key) = taken_key(message.building, &thing.id, &placements, &transforms) else {
            continue;
        };
        if taken.0.contains(&key) {
            commands.entity(message.thing).despawn();
        }
    }
}

/// Shut the lid opened with a chest's panel once that panel has closed.
pub fn shut_lid(panel: Res<Panel>, mut lid: ResMut<OpenLid>, mut joints: Query<&mut AshlarJoint>) {
    let Some(entity) = lid.0 else {
        return;
    };
    if matches!(panel.0, Some(PanelKind::Container { .. })) {
        return;
    }
    if let Ok(mut joint) = joints.get_mut(entity) {
        joint.close();
    }
    lid.0 = None;
}
