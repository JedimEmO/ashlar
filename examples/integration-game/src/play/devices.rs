//! The settlement's devices: the well that draws water, the lanterns that
//! are lit where they stand, and the yards' gates of two leaves.
//!
//! The well's windlass turns on a hinge called [`CRANK`] through a full turn.
//! The door rule opens it like any hinge, which winds it round once, and
//! [`wind_back`] lets it run back when it gets there: the bucket has come up.
//! Someone carrying an empty bucket fills it, and it becomes a bucket of
//! water.
//!
//! A loose lantern's file has a lit twin beside it, its own path with
//! `.ashlar` replaced by `@lit.ashlar`, which the content step writes with the
//! lantern's panes glowing. `E` on a lantern swaps its root for one on the
//! other file, with the same transform, the same [`AshlarThing`] and the same
//! look, and hangs a small warm light at its flame. [`Lit`] remembers which
//! are lit by the same key [`Taken`](super::taking::Taken) uses, so a lantern
//! that streams out lit comes back lit.
//!
//! A yard's gate wider than one leaf hangs two, `gate-{id}-a` and
//! `gate-{id}-b`, and shuts no portal, so nothing pairs them by the portal
//! they close. [`pair_leaves`] swings the other leaf with the one used.
use std::collections::{HashMap, HashSet};

use ashlar_bevy::prelude::{
    AshlarBuilding, AshlarJoint, AshlarSystems, AshlarThing, AshlarThingSpawned,
};
use bevy::prelude::*;

use super::{
    Inventory, Panel, PlaySet, Say, Target,
    taking::taken_key,
    things::{CRANK, LANTERN, Placements},
};

/// The keys of every lit lantern: `"<structure>@<x>,<z>/<thing id>"`. The
/// eighth resource a save would keep.
#[derive(Resource, Clone, Debug, Default)]
pub struct Lit(pub HashSet<String>);

/// On a lantern's light, a child of its root.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct LanternLight;

/// A lantern's flame in its own frame: over its candle, in the middle of its
/// panes.
pub const FLAME: [f32; 3] = [0.0, 0.13, 0.071];
/// How far a lantern's light reaches, metres.
pub const LANTERN_RANGE: f32 = 4.0;
/// How bright it is, lumens: about a candle's.
pub const LANTERN_LUMENS: f32 = 2_500.0;

/// Registers [`Lit`], [`wind_back`], [`light_lanterns`] and
/// [`relight_lanterns`].
pub fn plugin(app: &mut App) {
    app.init_resource::<Lit>().add_systems(
        Update,
        (
            wind_back.in_set(PlaySet::Tick),
            pair_leaves.in_set(PlaySet::Tick),
            light_lanterns
                .in_set(PlaySet::Act)
                .after(super::target::act),
            relight_lanterns.after(AshlarSystems::Spawn),
        ),
    );
}

/// Whether a joint is a well's windlass: its id is `"<instance>/crank"`.
#[must_use]
pub fn is_crank(joint: &AshlarJoint) -> bool {
    joint
        .id
        .rsplit_once('/')
        .map_or(joint.id.as_str(), |(_, id)| id)
        == CRANK
}

/// Let every windlass that has been wound a full turn run back, and fill a
/// carried bucket with what it brought up.
pub fn wind_back(
    mut joints: Query<&mut AshlarJoint>,
    mut inventory: ResMut<Inventory>,
    mut say: MessageWriter<Say>,
) {
    for mut joint in &mut joints {
        if !is_crank(&joint) {
            continue;
        }
        let Some([_, top]) = joint.limits() else {
            continue;
        };
        let wound = top > 0.0 && joint.target >= top - 1e-4 && joint.position >= top - 0.05;
        if !wound {
            continue;
        }
        joint.close();
        if inventory.0.take("bucket", 1) == 1 {
            inventory.0.add("water", 1);
            say.write(Say("You draw a bucket of water.".to_owned()));
        } else {
            say.write(Say(
                "The well's bucket comes up full, and you tip it back.".to_owned()
            ));
        }
    }
}

/// The leaf a yard gate's leaf is paired with: `.../gate-{id}-b` for
/// `.../gate-{id}-a` and the other way, or `None` for a joint that is not one.
#[must_use]
pub fn partner(id: &str) -> Option<String> {
    let (instance, joint) = id.rsplit_once('/').unwrap_or(("", id));
    if !joint.starts_with("gate-") {
        return None;
    }
    let other = if let Some(gate) = joint.strip_suffix("-a") {
        format!("{gate}-b")
    } else {
        format!("{}-a", joint.strip_suffix("-b")?)
    };
    Some(if instance.is_empty() {
        other
    } else {
        format!("{instance}/{other}")
    })
}

/// Swing the other leaf of a yard's gate whenever one leaf's target changes:
/// open when it opens, shut when it shuts.
#[allow(clippy::implicit_hasher, reason = "a system's own local state")]
pub fn pair_leaves(
    mut joints: Query<(Entity, &mut AshlarJoint, &ChildOf)>,
    mut last: Local<HashMap<Entity, f32>>,
) {
    let mut moved: Vec<(Entity, String, bool)> = Vec::new();
    for (entity, joint, parent) in &joints {
        let Some(other) = partner(&joint.id) else {
            continue;
        };
        let before = last.insert(entity, joint.target);
        if before.is_some_and(|before| (before - joint.target).abs() > 1e-6) {
            moved.push((parent.parent(), other, joint.target.abs() > 1e-6));
        }
    }
    for (root, other, open) in moved {
        for (entity, mut joint, parent) in &mut joints {
            if parent.parent() != root || joint.id != other {
                continue;
            }
            if open {
                joint.open();
            } else {
                joint.close();
            }
            last.insert(entity, joint.target);
        }
    }
}

/// The asset path of `lantern`'s other file: its lit twin's when `lit`, its
/// own when not.
#[must_use]
pub fn twin_path(path: &str, lit: bool) -> String {
    let unlit = path.replace("@lit.ashlar", ".ashlar");
    if lit {
        unlit.replace(".ashlar", "@lit.ashlar")
    } else {
        unlit
    }
}

/// What a lantern's root carries, for spawning it again on its other file.
type LanternRoot<'a> = (
    &'a AshlarBuilding,
    &'a Transform,
    &'a AshlarThing,
    &'a ChildOf,
    Option<&'a ashlar_bevy::anti_tiling::AshlarInstanceOverrides>,
);

/// Spawn `lantern` again on its lit or unlit file, with its light when lit,
/// and despawn the old root.
fn swap(
    commands: &mut Commands,
    server: &AssetServer,
    root: Entity,
    (building, transform, thing, parent, look): LanternRoot<'_>,
    lit: bool,
) {
    let Some(path) = server.get_path(building.building.id()) else {
        return;
    };
    let path = twin_path(&path.path().to_string_lossy(), lit);
    let mut child = commands.spawn((
        AshlarBuilding {
            building: server.load(path),
            materials: building.materials.clone(),
        },
        *transform,
        thing.clone(),
        Name::new(thing.id.clone()),
        ChildOf(parent.parent()),
    ));
    if let Some(look) = look {
        child.insert(*look);
    }
    if lit {
        child.with_child((
            LanternLight,
            PointLight {
                intensity: LANTERN_LUMENS,
                range: LANTERN_RANGE,
                color: Color::srgb(1.0, 0.62, 0.32),
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_translation(Vec3::from_array(FLAME)),
        ));
    }
    commands.entity(root).despawn();
}

/// `E` on a loose lantern lights it, or puts it out.
#[allow(
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn light_lanterns(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    target: Res<Target>,
    panel: Res<Panel>,
    server: Option<Res<AssetServer>>,
    roots: Query<LanternRoot<'static>>,
    placements: Placements,
    transforms: Query<(&Transform, Option<&ChildOf>)>,
    mut lit: ResMut<Lit>,
    mut say: MessageWriter<Say>,
    mut commands: Commands,
) {
    let pressed = keys.is_some_and(|keys| keys.just_pressed(KeyCode::KeyE));
    let (Some(aimed), Some(server)) = (&target.0, server) else {
        return;
    };
    if !pressed || panel.0.is_some() || aimed.thing.key.part != LANTERN {
        return;
    }
    let Ok(root) = roots.get(aimed.entity) else {
        return;
    };
    let Some(key) = taken_key(root.3.parent(), &root.2.id, &placements, &transforms) else {
        return;
    };
    let now = !lit.0.contains(&key);
    if now {
        lit.0.insert(key);
        say.write(Say("You light the lantern.".to_owned()));
    } else {
        lit.0.remove(&key);
        say.write(Say("You put the lantern out.".to_owned()));
    }
    swap(&mut commands, &server, aimed.entity, root, now);
}

/// A lantern [`Lit`] holds that streams back in on its unlit file is swapped
/// for its lit twin in the frame it appears.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn relight_lanterns(
    mut spawned: MessageReader<AshlarThingSpawned>,
    server: Option<Res<AssetServer>>,
    roots: Query<LanternRoot<'static>>,
    placements: Placements,
    transforms: Query<(&Transform, Option<&ChildOf>)>,
    lit: Res<Lit>,
    mut commands: Commands,
) {
    let Some(server) = server else {
        return;
    };
    for message in spawned.read() {
        let Ok(root) = roots.get(message.thing) else {
            continue;
        };
        if root.2.kind != LANTERN {
            continue;
        }
        let Some(key) = taken_key(message.building, &root.2.id, &placements, &transforms) else {
            continue;
        };
        let lit_file = server
            .get_path(root.0.building.id())
            .is_some_and(|path| path.path().to_string_lossy().ends_with("@lit.ashlar"));
        if lit.0.contains(&key) && !lit_file {
            swap(&mut commands, &server, message.thing, root, true);
        }
    }
}
