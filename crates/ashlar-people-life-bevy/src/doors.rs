//! Doors and gates that open for people who walk up to them, respecting ECS locks.

use ashlar_bevy::prelude::AshlarJoint;
use ashlar_people_bevy::{DrivePeople, PersonDrive};
use bevy::prelude::*;

/// Marker component placed on an [`AshlarJoint`] entity to prevent NPCs from automatically
/// opening it in passing (e.g. locked bulkheads, airlocks, or player-only rooms).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DoorLocked;

/// Opens the doors and gates driven people walk up to, and shuts them after them.
///
/// A door is an [`AshlarJoint`] that shuts and closes a portal (`!joint.closes.is_empty()`)
/// or whose leaf name starts with `gate`. Doors carrying [`DoorLocked`] or rejected by
/// `passes` are never opened by passersby.
pub struct OpenDoorsPlugin {
    /// A door opens for somebody who comes within this many metres of its pivot.
    pub opens: f32,
    /// And shuts again when nobody is within this many.
    pub shuts: f32,
    /// Whether the door whose joint has this id is one people open in passing.
    pub passes: fn(&str) -> bool,
}

impl Default for OpenDoorsPlugin {
    fn default() -> Self {
        Self {
            opens: 2.3,
            shuts: 3.0,
            passes: |_| true,
        }
    }
}

impl Plugin for OpenDoorsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(DoorReach {
            opens: self.opens,
            shuts: self.shuts,
            passes: self.passes,
        })
        .add_systems(Update, hold_doors.after(DrivePeople::Apply));
    }
}

#[derive(Resource, Clone, Copy, Debug)]
struct DoorReach {
    opens: f32,
    shuts: f32,
    passes: fn(&str) -> bool,
}

#[derive(Component, Clone, Copy, Debug)]
struct HeldOpen;

#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
fn hold_doors(
    mut commands: Commands,
    reach: Res<DoorReach>,
    people: Query<(&Transform, &Visibility), With<PersonDrive>>,
    mut joints: Query<(
        Entity,
        &mut AshlarJoint,
        &GlobalTransform,
        Has<HeldOpen>,
        Has<DoorLocked>,
    )>,
) {
    let about: Vec<Vec3> = people
        .iter()
        .filter(|(_, visibility)| **visibility != Visibility::Hidden)
        .map(|(transform, _)| transform.translation)
        .collect();
    for (entity, mut joint, at, held, locked) in &mut joints {
        let name = joint
            .id
            .rsplit_once('/')
            .map_or(joint.id.as_str(), |(_, name)| name);
        if !joint.kind.shuts()
            || (joint.closes.is_empty() && !name.starts_with("gate"))
            || !(reach.passes)(&joint.id)
        {
            continue;
        }
        if locked {
            if held {
                joint.close();
                commands.entity(entity).remove::<HeldOpen>();
            }
            continue;
        }
        let pivot = at.translation();
        let nearest = about
            .iter()
            .filter(|feet| (feet.y - pivot.y).abs() < 3.0)
            .map(|feet| feet.xz().distance(pivot.xz()))
            .fold(f32::INFINITY, f32::min);
        #[allow(clippy::float_cmp, reason = "a shut target is exactly zero")]
        let shut = joint.target == 0.0;
        if shut && nearest < reach.opens {
            joint.open();
            commands.entity(entity).insert(HeldOpen);
        } else if held && nearest > reach.shuts {
            joint.close();
            commands.entity(entity).remove::<HeldOpen>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_door_marker_is_zero_sized() {
        assert_eq!(std::mem::size_of::<DoorLocked>(), 0);
    }
}
