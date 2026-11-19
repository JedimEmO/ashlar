//! `E` opens and shuts the door in reach.
//!
//! A door is any joint that can shut: a hinge or a slider. The one in reach is
//! the nearest such joint whose pivot is within [`REACH`] of the eye. A rotor
//! (the windmill's sails) or a swing (a banner) is never picked, since it has
//! nothing to open. Toggling sets the joint's target, and the plugin's driver
//! swings it there; a shut door's proxies are moving shapes in
//! [`Collisions`](crate::colliders::Collisions), so the doorway is passable
//! the moment the leaf has moved out of it.
//!
//! This is the template's fallback. A game that owns `E` itself, as the play
//! layer does by using what the crosshair is on, inserts [`UseKeyTaken`], and
//! the nearest door is then left alone.
use ashlar_bevy::prelude::AshlarJoint;
use bevy::prelude::*;

use crate::SliceCamera;

/// How far from the eye a door's pivot may be for `E` to reach it, metres.
pub const REACH: f32 = 2.5;

/// Present when something else owns `E`; [`use_doors`] then does not run.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UseKeyTaken;

/// The door `E` would use now, for the HUD.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct DoorInReach(pub Option<Door>);

/// A door in reach.
#[derive(Clone, Debug, PartialEq)]
pub struct Door {
    /// The joint entity.
    pub entity: Entity,
    /// The joint's own id, without its placement: `front-door`.
    pub name: String,
    /// Whether `E` would open it (its target is shut) rather than shut it.
    pub opens: bool,
}

/// Registers the door in reach and the key, unless [`UseKeyTaken`] is there.
pub fn plugin(app: &mut App) {
    app.init_resource::<DoorInReach>().add_systems(
        Update,
        use_doors
            .after(crate::colliders::drive_walker)
            .run_if(not(resource_exists::<UseKeyTaken>)),
    );
}

/// Find the nearest door in reach of the eye, and toggle it on `E`.
pub fn use_doors(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    cameras: Query<&GlobalTransform, With<SliceCamera>>,
    mut joints: Query<(Entity, &mut AshlarJoint, &GlobalTransform)>,
    mut reach: ResMut<DoorInReach>,
) {
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        reach.set_if_neq(DoorInReach(None));
        return;
    };
    let nearest = joints
        .iter()
        .filter(|(_, joint, _)| joint.kind.shuts())
        .map(|(entity, _, at)| (entity, at.translation().distance(eye)))
        .filter(|&(_, distance)| distance <= REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(entity, _)| entity);
    let Some(entity) = nearest else {
        reach.set_if_neq(DoorInReach(None));
        return;
    };
    let Ok((_, mut joint, _)) = joints.get_mut(entity) else {
        return;
    };
    if keys.is_some_and(|keys| keys.just_pressed(KeyCode::KeyE)) {
        joint.toggle();
    }
    let name = joint
        .id
        .rsplit_once('/')
        .map_or(joint.id.as_str(), |(_, name)| name)
        .to_owned();
    #[allow(clippy::float_cmp, reason = "a shut target is exactly zero")]
    let opens = joint.target == 0.0;
    reach.set_if_neq(DoorInReach(Some(Door {
        entity,
        name,
        opens,
    })));
}
