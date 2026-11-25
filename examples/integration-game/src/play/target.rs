//! What the crosshair is on, and what `E` does to it.
//!
//! [`aim`] casts a ray from the camera along its forward against the
//! collision world, the same proxies the walker collides with, so you cannot
//! use what you cannot reach: a shut door hides the chest behind it, and a
//! wall hides the door on its far side. [`act`] then does what `E` asks of
//! that one thing, never of the nearest one.
//!
//! A door opens with every joint of its placement that shuts the same portal,
//! so a gate's two leaves swing together. A chest opens its lid as its panel
//! opens, whether the crosshair is on the lid or on the body.
use ashlar_bevy::{film::AshlarFocus, prelude::AshlarJoint};
use bevy::prelude::*;

use super::{
    Act, Aimed, Containers, Locks, Panel, PanelAction, PanelKind, PlaySet, Resting, Say, Target,
    ThingKey,
    taking::{OpenLid, TakeThing},
    things::{LID, Placements, Resolver, contents, lock},
};
use ashlar_people_life_bevy::Villager;

use crate::{
    SliceCamera,
    colliders::{Collisions, MouseLook, Player},
    people,
};

/// How far from the eye a thing can be used, metres: a door leaf from the
/// doorstep, a chest at your feet.
pub const USE_REACH: f32 = 2.6;

/// Registers [`aim`], [`act`] and the line that says the mouse's speed.
pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (
            aim.in_set(PlaySet::Aim),
            (act, say_sensitivity).in_set(PlaySet::Act),
            shut_locked.in_set(PlaySet::Tick),
        ),
    );
}

/// Shut each locked door as it spawns, unless its lock has been opened.
///
/// The recipes start the keep's leaves and postern open, and a root that
/// spawns again starts them open again, so this puts them back every time.
pub fn shut_locked(
    mut joints: Query<(&mut AshlarJoint, &ChildOf), Added<AshlarJoint>>,
    placements: Placements,
    locks: Res<Locks>,
) {
    for (mut joint, parent) in &mut joints {
        if !joint.kind.shuts() {
            continue;
        }
        let Some(placement) = placements.of(parent.parent()) else {
            continue;
        };
        let id = joint.id.clone();
        let (instance, part) = id.rsplit_once('/').unwrap_or(("", id.as_str()));
        let key = ThingKey {
            structure: placement.structure.clone(),
            instance: instance.to_owned(),
            part: part.to_owned(),
        };
        if lock(&key).is_some() && !locks.unlocked.contains(&placement.state(instance)) {
            joint.position = 0.0;
            joint.target = 0.0;
        }
    }
}

/// Cast the crosshair's ray and write the [`Target`]: the thing it met
/// first within [`USE_REACH`], or nothing. A flying camera aims at nothing.
///
/// The lens holds what is aimed at in focus: [`AshlarFocus::hold`] is its
/// distance, so the thing about to be used is never drawn out of focus.
pub fn aim(
    collisions: Res<Collisions>,
    cameras: Query<&Transform, With<SliceCamera>>,
    mut focus: Query<&mut AshlarFocus, With<SliceCamera>>,
    players: Query<&Player>,
    resolver: Resolver,
    mut target: ResMut<Target>,
) {
    let flying = players.iter().any(|player| player.flying);
    let aimed = cameras.iter().next().filter(|_| !flying).and_then(|eye| {
        let hit = collisions
            .0
            .cast_ray(eye.translation, *eye.forward(), USE_REACH)?;
        let (thing, entity) = resolver.thing(&hit)?;
        Some(Aimed {
            thing,
            entity,
            distance: hit.distance,
            point: hit.point,
        })
    });
    let hold = aimed.as_ref().map(|aimed| aimed.distance);
    for mut focus in &mut focus {
        let moved = match (focus.hold, hold) {
            (Some(a), Some(b)) => (a - b).abs() > 1e-3,
            (a, b) => a.is_some() != b.is_some(),
        };
        if moved {
            focus.hold = hold;
        }
    }
    target.set_if_neq(Target(aimed));
}

/// Act on the target, or on the open panel, for `E`, `Esc`, `Tab` and `Space`.
///
/// With a panel open, `E`, `Esc` and `Tab` close it, and `Space` in a
/// container takes everything. With none, `Tab` opens what you carry and `E`
/// uses the target. Nothing is used while resting, or while the player is
/// not in control (a still) or flies.
#[allow(
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn act(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    players: Query<&Player>,
    target: Res<Target>,
    resting: Res<Resting>,
    mut panel: ResMut<Panel>,
    mut containers: ResMut<Containers>,
    mut locks: ResMut<Locks>,
    mut joints: Query<(Entity, &mut AshlarJoint, &ChildOf)>,
    mut say: MessageWriter<Say>,
    mut actions: MessageWriter<PanelAction>,
    mut takes: MessageWriter<TakeThing>,
    mut lid: ResMut<OpenLid>,
    residents: Query<&Villager>,
) {
    let pressed = |key: KeyCode| keys.as_ref().is_some_and(|keys| keys.just_pressed(key));
    if let Some(open) = &panel.0 {
        if pressed(KeyCode::KeyE) || pressed(KeyCode::Escape) || pressed(KeyCode::Tab) {
            panel.0 = None;
        } else if pressed(KeyCode::Space) && matches!(open, PanelKind::Container { .. }) {
            actions.write(PanelAction::TakeAll);
        }
        return;
    }
    let in_control = players
        .iter()
        .all(|player| player.controlled && !player.flying);
    if resting.0 || !in_control {
        return;
    }
    if pressed(KeyCode::Tab) {
        panel.0 = Some(PanelKind::Inventory);
        return;
    }
    if !pressed(KeyCode::KeyE) {
        return;
    }
    let Some(aimed) = &target.0 else {
        return;
    };
    let thing = &aimed.thing;
    match thing.act {
        Some(Act::Open) => swing(&mut joints, aimed.entity, true),
        Some(Act::Close) => swing(&mut joints, aimed.entity, false),
        Some(Act::Locked) => {
            say.write(Say("Locked.".to_owned()));
        }
        Some(Act::Unlock) => {
            locks.unlocked.insert(thing.state.clone());
            say.write(Say("You turn the iron key.".to_owned()));
            swing(&mut joints, aimed.entity, true);
        }
        Some(Act::Search) => {
            containers
                .0
                .entry(thing.state.clone())
                .or_insert_with(|| contents(&thing.state, &thing.key));
            panel.0 = Some(PanelKind::Container {
                state: thing.state.clone(),
                name: thing.name.clone(),
            });
            lid.0 = open_lid(&mut joints, aimed.entity, &thing.key.instance);
        }
        Some(Act::Read(text)) => panel.0 = Some(PanelKind::Read(text)),
        Some(Act::Take(item)) => {
            takes.write(TakeThing {
                root: aimed.entity,
                key: thing.state.clone(),
                item,
            });
        }
        Some(Act::Ask) => {
            if let Ok(resident) = residents.get(aimed.entity) {
                say.write(Say(people::said(resident)));
            }
        }
        None => {}
    }
}

/// Open or shut the joint `entity`, and with it every joint of the same root
/// and placement that shuts a portal it shuts: both leaves of a gate.
pub fn swing(joints: &mut Query<(Entity, &mut AshlarJoint, &ChildOf)>, entity: Entity, open: bool) {
    let Ok((_, joint, parent)) = joints.get(entity) else {
        return;
    };
    let root = parent.parent();
    let instance = placement_of(&joint.id).to_owned();
    let closes = joint.closes.clone();
    for (each, mut joint, parent) in joints.iter_mut() {
        let paired = each == entity
            || (parent.parent() == root
                && placement_of(&joint.id) == instance
                && joint.closes.iter().any(|portal| closes.contains(portal)));
        if !paired {
            continue;
        }
        if open {
            joint.open();
        } else {
            joint.close();
        }
    }
}

/// Open the lid of the chest `instance` that `entity` is, or is the lid of,
/// and answer the lid's joint; `None` for a chest with no lid.
fn open_lid(
    joints: &mut Query<(Entity, &mut AshlarJoint, &ChildOf)>,
    entity: Entity,
    instance: &str,
) -> Option<Entity> {
    let root = joints
        .get(entity)
        .map_or(entity, |(_, _, parent)| parent.parent());
    let id = format!("{instance}/{LID}");
    let (found, mut joint, _) = joints
        .iter_mut()
        .find(|(_, joint, parent)| parent.parent() == root && joint.id == id)?;
    joint.open();
    Some(found)
}

/// The placement part of a joint's `"<instance>/<joint>"` id.
fn placement_of(id: &str) -> &str {
    id.rsplit_once('/').map_or("", |(instance, _)| instance)
}

/// Say the mouse's new speed when `-` or `=` changes it.
pub fn say_sensitivity(
    look: Option<Res<MouseLook>>,
    mut last: Local<Option<f32>>,
    mut say: MessageWriter<Say>,
) {
    let Some(look) = look else {
        return;
    };
    let now = look.sensitivity;
    if last.is_some_and(|last| (last - now).abs() > f32::EPSILON) {
        say.write(Say(format!(
            "Mouse speed {:.1} milliradians a pixel.",
            now * 1000.0
        )));
    }
    *last = Some(now);
}
