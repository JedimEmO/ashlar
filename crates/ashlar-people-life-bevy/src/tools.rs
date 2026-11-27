//! The tool of a villager's work, in their hands while they are at it.

use ashlar_bevy::prelude::AshlarThing;
use ashlar_people_bevy::{
    AnimatePeople, AshlarPerson, DrivePeople, PersonSpawned, SocketId, anim::Side,
};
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
/// ([`AshlarThing`]) by its id, with the work it is for. Whoever takes it up for that work
/// at the place, as [`Life::takes_tool`] says, has it; a second person at the same work
/// goes without.
///
/// It goes from where it lies into the hands over [`GRASP`] seconds once a hand has come
/// down to it, as [`Villager::grasp`] says, and back over the ones before a hand comes
/// down to let it go, so it does not jump the little that is left between where it lies
/// and where a hand closes on it.
///
/// A village's tool says where it is held. `grip`, when it is given, says so instead, by
/// the tool's id. A tool for two hands runs through both: the hand nearer the chest holds
/// it at its grip, and its head lies past the other, the hand the clip of the work works
/// furthest from the chest with ([`Villager::far_hand`]). A tool's handle has to lie along
/// its own `x` with the head at `-x`, as the kit's tools lie flat. One for one hand is in
/// the right hand, turned as its grip is.
///
/// [`Life::takes_tool`]: ashlar_people_life::Life::takes_tool
/// [`GRASP`]: crate::GRASP
#[derive(Default)]
pub struct CarryToolsPlugin {
    /// Where the tool with this id is held, when not as the village says.
    pub grip: Option<fn(&str) -> Grip>,
}

impl Plugin for CarryToolsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ToolGrip(self.grip)).add_systems(
            Update,
            carry_tools.after(DrivePeople::Apply).after(AnimatePeople),
        );
    }
}

/// Where each tool is held, when the game says.
#[derive(Resource)]
struct ToolGrip(Option<fn(&str) -> Grip>);

impl ToolGrip {
    /// Where the tool `id` is held: as the game says, or as the village's `tool` does.
    fn of(&self, id: &str, tool: Option<&ashlar_people_life::Tool>) -> Grip {
        if let Some(grip) = self.0 {
            return grip(id);
        }
        tool.map_or(
            Grip {
                at: Vec3::ZERO,
                both_hands: false,
            },
            |tool| Grip {
                at: Vec3::from_array(tool.grip),
                both_hands: tool.both_hands,
            },
        )
    }
}

/// On a tool in somebody's hand: where it lay, in its building's frame.
#[derive(Component, Clone, Copy, Debug)]
struct Lay(Transform);

/// A tool held by `grip`, in the world, with the hand that holds it at its grip at `near`.
/// A tool for two hands runs from there through `far`, the other hand, and its head, at
/// its own `-x`, lies past that one. One for one hand sits as `near` is turned, and `far`
/// is not used.
#[must_use]
pub fn in_hands(grip: Grip, near: &GlobalTransform, far: Vec3) -> Transform {
    let rotation = if grip.both_hands {
        // Its `+x` runs from the head to the end it is held at.
        let along = (near.translation() - far).normalize_or(Vec3::X);
        // Its flat side keeps as near to up as the handle allows.
        let up = (Vec3::Y - along * along.y).normalize_or(Vec3::Z);
        Quat::from_mat3(&Mat3::from_cols(along, up, along.cross(up)))
    } else {
        near.rotation()
    };
    Transform {
        translation: near.translation() - rotation * grip.at,
        rotation,
        scale: Vec3::ONE,
    }
}

/// The hand that holds a tool at its grip and the other, of the `right` hand and the
/// `left`: for a tool in both, the one nearer the chest and the far one, past which its
/// head lies, as the work holds it; a tool for one hand is in the right.
fn near_and_far<T>(both: bool, far_hand: Option<Side>, right: T, left: T) -> [T; 2] {
    match far_hand {
        Some(Side::Left) if both => [right, left],
        _ if both => [left, right],
        _ => [right, left],
    }
}

/// `rest` taken `grasp` of the way to `held`: where a tool is as it goes from where it lay
/// into the hands.
#[must_use]
pub fn on_the_way(rest: &GlobalTransform, held: &GlobalTransform, grasp: f32) -> GlobalTransform {
    let (rest, held) = (rest.compute_transform(), held.compute_transform());
    GlobalTransform::from(Transform {
        translation: rest.translation.lerp(held.translation, grasp),
        rotation: rest.rotation.slerp(held.rotation, grasp),
        scale: rest.scale.lerp(held.scale, grasp),
    })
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
    let mut held: Vec<(&str, [Entity; 2], f32)> = Vec::new();
    for (villager, person, visibility) in &people {
        let Some((doing, place)) = villager.doing() else {
            continue;
        };
        if !villager.holding() || *visibility == Visibility::Hidden {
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
            && !held.iter().any(|(thing, ..)| *thing == tool.thing)
        {
            let both = grip.of(&tool.thing, Some(tool)).both_hands;
            let hands = near_and_far(both, villager.far_hand(), *right, *left);
            held.push((&tool.thing, hands, villager.grasp()));
        }
    }
    let tool_of = |id: &str| {
        places
            .iter()
            .flat_map(|place| &place.tools)
            .find(|tool| tool.thing == id)
    };
    // Which tools there are, then where each hand is, then the tools moved: the hands
    // are read from every transform, the tools' among them.
    let tools: Vec<(
        Entity,
        Entity,
        Option<([Entity; 2], f32)>,
        Option<Transform>,
    )> = world
        .p1()
        .iter()
        .filter(|(_, thing, ..)| tool_of(&thing.id).is_some())
        .map(|(entity, thing, transform, parent, lay)| {
            let hand = held
                .iter()
                .find(|(id, ..)| *id == thing.id)
                .map(|(_, hands, grasp)| (*hands, *grasp));
            (
                entity,
                parent.parent(),
                hand,
                Some(lay.map_or(*transform, |lay| lay.0)),
            )
        })
        .collect();
    let mut moved: Vec<(Entity, GlobalTransform, Vec3, GlobalTransform)> = Vec::new();
    for &(entity, building, hands, _) in &tools {
        let Some(([near, far], _)) = hands else {
            continue;
        };
        let helper = world.p0();
        let (Ok(near), Ok(far), Ok(building)) = (
            helper.compute_global_transform(near),
            helper.compute_global_transform(far),
            helper.compute_global_transform(building),
        ) else {
            continue;
        };
        moved.push((entity, near, far.translation(), building));
    }
    let mut things = world.p1();
    for (entity, _, hand, rest) in tools {
        let Ok((_, thing, mut transform, _, lay)) = things.get_mut(entity) else {
            continue;
        };
        let Some((_, grasp)) = hand else {
            if let Some(lay) = lay {
                *transform = lay.0;
                commands.entity(entity).remove::<Lay>();
            }
            continue;
        };
        let Some((_, near, far, building)) = moved.iter().find(|(tool, ..)| *tool == entity) else {
            continue;
        };
        let rest = rest.unwrap_or(*transform);
        if lay.is_none() {
            commands.entity(entity).insert(Lay(rest));
        }
        let held_by = grip.of(&thing.id, tool_of(&thing.id));
        let in_hands = GlobalTransform::from(in_hands(held_by, near, *far));
        let lying = building.mul_transform(rest);
        let world = on_the_way(&lying, &in_hands, grasp);
        *transform = world.reparented_to(building);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_for_two_hands_runs_through_both_with_its_head_past_the_far_one() {
        // A rake worked as the hoe works it: the near hand high by the chest, the far one
        // low and out in front.
        let near = GlobalTransform::from_xyz(0.1, 1.2, 0.2);
        let far = Vec3::new(-0.2, 0.7, 0.6);
        let grip = Grip {
            at: Vec3::new(0.31, 0.015, 0.175),
            both_hands: true,
        };
        let rake = in_hands(grip, &near, far);
        // The point it is held at is in the near hand.
        let held = rake.transform_point(grip.at);
        assert!(held.distance(near.translation()) < 1e-4);
        // The far hand is on the handle's line, on the side of the head, and the head is
        // the lower end.
        let handle = rake.rotation * Vec3::NEG_X;
        let to_far = far - near.translation();
        assert!(
            to_far.cross(handle).length() < 1e-4,
            "the far hand is off the handle"
        );
        assert!(to_far.dot(handle) > 0.0, "the head is past the far hand");
        let tines = rake.transform_point(Vec3::new(-0.73, 0.0, 0.175));
        let top = rake.transform_point(Vec3::new(0.73, 0.0, 0.175));
        assert!(
            tines.y < top.y,
            "the head is down at the ground: {tines} {top}"
        );

        // A tool for one hand turns as the hand does.
        let turned = GlobalTransform::from(
            Transform::from_xyz(0.0, 1.0, 0.0).with_rotation(Quat::from_rotation_y(1.0)),
        );
        let one = Grip {
            at: Vec3::new(-0.08, 0.015, 0.05),
            both_hands: false,
        };
        let hammer = in_hands(one, &turned, far);
        assert!(hammer.rotation.angle_between(Quat::from_rotation_y(1.0)) < 1e-4);
    }

    #[test]
    fn a_tool_goes_from_where_it_lies_to_the_hands_by_degrees() {
        let lying = GlobalTransform::from(Transform::from_xyz(1.0, 0.0, 0.5));
        let held = GlobalTransform::from(
            Transform::from_xyz(1.1, 0.3, 0.5).with_rotation(Quat::from_rotation_z(1.2)),
        );
        assert_eq!(on_the_way(&lying, &held, 0.0), lying);
        let all = on_the_way(&lying, &held, 1.0).compute_transform();
        assert!(all.translation.distance(Vec3::new(1.1, 0.3, 0.5)) < 1e-5);
        assert!(all.rotation.angle_between(Quat::from_rotation_z(1.2)) < 1e-4);
        let half = on_the_way(&lying, &held, 0.5).compute_transform();
        assert!(half.translation.distance(Vec3::new(1.05, 0.15, 0.5)) < 1e-5);
        assert!((half.rotation.angle_between(Quat::IDENTITY) - 0.6).abs() < 1e-4);
    }
}
