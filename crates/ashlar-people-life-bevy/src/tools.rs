//! The tool of a villager's work, in their hands while they are at it.

use ashlar_bevy::prelude::AshlarThing;
use ashlar_people_bevy::{AnimatePeople, AshlarPerson, DrivePeople, PersonSpawned, SocketId};
use bevy::{prelude::*, transform::helper::TransformHelper};

use crate::{VillageLife, Villager};

/// Where on a tool it is held, in the tool's own frame, and whether it takes two hands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    /// The point of the tool in the right hand.
    pub at: Vec3,
    /// Whether the left hand holds it too, further down the handle.
    pub both_hands: bool,
}

/// Puts the tool of a villager's work in their hands while they are at it, and back
/// where it lay when they stop.
///
/// A place of the village names its tools, each a loose thing of the world
/// ([`AshlarThing`]) by its id, with the work it is for. Whoever is doing that work at
/// the place has it; a second person at the same work goes without.
///
/// `grip` says where a tool is held, by its id. A tool for two hands runs through both:
/// its handle is the line from the left hand to the right, the head past the right, so
/// a tool's handle has to lie along its own `x` with the head at `+x`. One for one hand
/// sits as the right hand's grip is turned.
pub struct CarryToolsPlugin {
    /// Where the tool with this id is held.
    pub grip: fn(&str) -> Grip,
}

impl Default for CarryToolsPlugin {
    fn default() -> Self {
        Self {
            grip: |_| Grip {
                at: Vec3::new(-0.08, 0.015, 0.05),
                both_hands: false,
            },
        }
    }
}

impl Plugin for CarryToolsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ToolGrip(self.grip)).add_systems(
            Update,
            carry_tools.after(DrivePeople::Apply).after(AnimatePeople),
        );
    }
}

/// Where each tool is held.
#[derive(Resource)]
struct ToolGrip(fn(&str) -> Grip);

/// On a tool in somebody's hand: where it lay, in its building's frame.
#[derive(Component, Clone, Copy, Debug)]
struct Lay(Transform);

/// A tool held by `grip`, in the world, with the right hand at `right` and the left at
/// `left`.
#[must_use]
pub fn in_hands(grip: Grip, right: &GlobalTransform, left: Vec3) -> Transform {
    let rotation = if grip.both_hands {
        let along = (right.translation() - left).normalize_or(Vec3::X);
        // Its flat side keeps as near to up as the handle allows.
        let up = (Vec3::Y - along * along.y).normalize_or(Vec3::Z);
        Quat::from_mat3(&Mat3::from_cols(along, up, along.cross(up)))
    } else {
        right.rotation()
    };
    Transform {
        translation: right.translation() - rotation * grip.at,
        rotation,
        scale: Vec3::ONE,
    }
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
fn carry_tools(
    mut commands: Commands,
    village: Res<VillageLife>,
    grip: Res<ToolGrip>,
    people: Query<(&Villager, &AshlarPerson, &Visibility), With<PersonSpawned>>,
    mut world: ParamSet<(
        TransformHelper,
        Query<(Entity, &AshlarThing, &mut Transform, &ChildOf, Option<&Lay>)>,
    )>,
) {
    let Some(life) = village.0.as_ref() else {
        return;
    };
    let places = &life.village().places;
    let mut held: Vec<(&str, [Entity; 2])> = Vec::new();
    for (villager, person, visibility) in &people {
        let Some((doing, place)) = villager.doing() else {
            continue;
        };
        if !villager.holding() {
            continue;
        }
        if *visibility == Visibility::Hidden {
            continue;
        }
        let (Some(right), Some(left)) = (
            person.socket_entities.get(&SocketId::HandGripR),
            person.socket_entities.get(&SocketId::HandGripL),
        ) else {
            continue;
        };
        let tool = places[usize::from(place)]
            .tools
            .iter()
            .find(|tool| tool.doing == doing);
        if let Some(tool) = tool
            && !held.iter().any(|(thing, _)| *thing == tool.thing)
        {
            held.push((&tool.thing, [*right, *left]));
        }
    }
    // Which tools there are, then where each hand is, then the tools moved: the hands
    // are read from every transform, the tools' among them.
    let is_tool = |id: &str| {
        places
            .iter()
            .any(|place| place.tools.iter().any(|tool| tool.thing == id))
    };
    let tools: Vec<(Entity, Entity, Option<[Entity; 2]>, bool)> = world
        .p1()
        .iter()
        .filter(|(_, thing, ..)| is_tool(&thing.id))
        .map(|(entity, thing, _, parent, lay)| {
            let hand = held
                .iter()
                .find(|(id, _)| *id == thing.id)
                .map(|(_, hands)| *hands);
            (entity, parent.parent(), hand, lay.is_some())
        })
        .collect();
    let mut moved: Vec<(Entity, GlobalTransform, Vec3, GlobalTransform)> = Vec::new();
    for &(entity, building, hands, _) in &tools {
        let Some([right, left]) = hands else {
            continue;
        };
        let helper = world.p0();
        let (Ok(right), Ok(left), Ok(building)) = (
            helper.compute_global_transform(right),
            helper.compute_global_transform(left),
            helper.compute_global_transform(building),
        ) else {
            continue;
        };
        moved.push((entity, right, left.translation(), building));
    }
    let mut things = world.p1();
    for (entity, _, hand, lying) in tools {
        let Ok((_, thing, mut transform, _, lay)) = things.get_mut(entity) else {
            continue;
        };
        if hand.is_none() {
            if let Some(lay) = lay {
                *transform = lay.0;
                commands.entity(entity).remove::<Lay>();
            }
            continue;
        }
        let Some((_, right, left, building)) = moved.iter().find(|(tool, ..)| *tool == entity)
        else {
            continue;
        };
        if !lying {
            commands.entity(entity).insert(Lay(*transform));
        }
        let world = GlobalTransform::from(in_hands((grip.0)(&thing.id), right, *left));
        *transform = world.reparented_to(building);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_for_two_hands_runs_through_both_with_its_head_past_the_right() {
        let right = GlobalTransform::from_xyz(0.3, 1.0, 0.2);
        let left = Vec3::new(-0.1, 1.3, 0.1);
        let grip = Grip {
            at: Vec3::new(0.05, 0.015, 0.12),
            both_hands: true,
        };
        let broom = in_hands(grip, &right, left);
        // The point it is held at is in the right hand.
        let held = broom.transform_point(grip.at);
        assert!(held.distance(right.translation()) < 1e-4);
        // The left hand is on the handle's line, on the side away from the head.
        let handle = broom.rotation * Vec3::X;
        let to_left = left - right.translation();
        assert!(
            to_left.cross(handle).length() < 1e-4,
            "the left hand is off the handle"
        );
        assert!(to_left.dot(handle) < 0.0, "the head is past the right hand");

        // A tool for one hand turns as the hand does.
        let turned = GlobalTransform::from(
            Transform::from_xyz(0.0, 1.0, 0.0).with_rotation(Quat::from_rotation_y(1.0)),
        );
        let one = Grip {
            at: Vec3::new(-0.08, 0.015, 0.05),
            both_hands: false,
        };
        let hammer = in_hands(one, &turned, left);
        assert!(hammer.rotation.angle_between(Quat::from_rotation_y(1.0)) < 1e-4);
    }
}
