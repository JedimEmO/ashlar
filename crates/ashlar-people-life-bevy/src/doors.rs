//! Doors and gates that open for people who walk up to them.

use ashlar_bevy::prelude::AshlarJoint;
use ashlar_people_bevy::{DrivePeople, PersonDrive};
use bevy::prelude::*;

/// Opens the doors and gates driven people walk up to, and shuts them after them.
///
/// A door is a joint of a building that shuts and closes a doorway; a gate is one whose
/// id ends in a name that starts with `gate`. A lid or a shutter is neither, and nobody
/// opens one in passing. A door the player left open is left open.
///
/// It does not depend on a plan of the day: anybody with a
/// [`PersonDrive`] who is seen opens a door.
pub struct OpenDoorsPlugin {
    /// A door opens for somebody who comes within this many metres of its pivot.
    pub opens: f32,
    /// And shuts again when nobody is within this many.
    pub shuts: f32,
    /// Whether the door whose joint has this id is one people open in passing: an
    /// airlock's, which a panel cycles, is not. Every door is, by default.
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

/// How near somebody comes before a door opens, and how far off before it shuts.
#[derive(Resource, Clone, Copy, Debug)]
struct DoorReach {
    opens: f32,
    shuts: f32,
    passes: fn(&str) -> bool,
}

/// On a door or a gate a person has opened, so it is shut after them and one the player
/// left open is not.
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
    mut joints: Query<(Entity, &mut AshlarJoint, &GlobalTransform, Has<HeldOpen>)>,
) {
    let about: Vec<Vec3> = people
        .iter()
        .filter(|(_, visibility)| **visibility != Visibility::Hidden)
        .map(|(transform, _)| transform.translation)
        .collect();
    for (entity, mut joint, at, held) in &mut joints {
        // A door shuts a doorway, and a gate says what it is. A chest's lid and a
        // shutter are hinges too, and nobody opens those in passing.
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
