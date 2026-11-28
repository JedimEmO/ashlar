//! The tool or prop of a villager's work, in their hands or socket while they are at it,
//! with optional 2-bone Arm IK reach hints during pickup/putdown transitions.

use ashlar_bevy::prelude::AshlarThing;
use ashlar_people_bevy::{
    AnimatePeople, AshlarPerson, DrivePeople, PersonSpawned, SocketId, anim::Side,
};
use bevy::{prelude::*, transform::helper::TransformHelper};

use crate::{VillageLife, Villager};

/// Where on a tool it is held, in the tool's own frame, and whether it takes two hands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    /// The point of the tool in the primary hand.
    pub at: Vec3,
    /// Whether the secondary hand holds it too, further down the handle.
    pub both_hands: bool,
}

/// Optional Arm IK target emitted on a villager while they are reaching down to pick up
/// or put down a tool (`0.0 < grasp < 1.0`), so animation systems can blend a 2-bone
/// `Pose::reach_hand` onto the exact tool handle.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct ToolReachTarget {
    /// World position of the tool's grip point where it lies.
    pub world_pos: Vec3,
    /// Blend weight in `[0.0, 1.0]`.
    pub weight: f32,
}

/// Puts the tool of a villager's work in their hands (or custom [`SocketId`]) while they
/// are at it, and back where it lay when they stop.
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

#[derive(Resource)]
struct ToolGrip(Option<fn(&str) -> Grip>);

impl ToolGrip {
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

/// Maps a string socket name from [`Tool::socket`](ashlar_people_life::Tool::socket) to a
/// [`SocketId`].
fn parse_socket(name: &str) -> Option<SocketId> {
    if let Some(id) = SocketId::from_name(name) {
        return Some(id);
    }
    match name {
        "right_hand" => Some(SocketId::HandGripR),
        "left_hand" => Some(SocketId::HandGripL),
        "hip_r" => Some(SocketId::HipRight),
        "hip_l" => Some(SocketId::HipLeft),
        "back" => Some(SocketId::BackPrimary),
        "head" => Some(SocketId::HeadCrown),
        "chest" => Some(SocketId::ChestEmblem),
        _ => None,
    }
}

#[derive(Component, Clone, Copy, Debug)]
struct Lay(Transform);

/// A tool held by `grip`, in the world, with the primary hand at `near` and secondary hand
/// at `far` (used when `grip.both_hands` is `true`).
#[must_use]
pub fn in_hands(grip: Grip, near: &GlobalTransform, far: Vec3) -> Transform {
    let rotation = if grip.both_hands {
        let along = (near.translation() - far).normalize_or(Vec3::X);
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

fn near_and_far<T>(both: bool, far_hand: Option<Side>, right: T, left: T) -> [T; 2] {
    match far_hand {
        Some(Side::Left) if both => [right, left],
        _ if both => [left, right],
        _ => [right, left],
    }
}

/// `rest` taken `grasp` of the way to `held`.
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
    clippy::too_many_lines,
    reason = "a Bevy system coordinating held tools and Arm IK reach targets"
)]
fn carry_tools(
    mut commands: Commands,
    village: Res<VillageLife>,
    grip: Res<ToolGrip>,
    people: Query<(Entity, &Villager, &AshlarPerson, &Visibility), With<PersonSpawned>>,
    mut world: ParamSet<(
        TransformHelper,
        Query<(Entity, &AshlarThing, &mut Transform, &ChildOf, Option<&Lay>)>,
    )>,
) {
    let Some(life) = village.0.as_ref() else {
        return;
    };
    let places = &life.village().places;
    let mut held: Vec<(Entity, &str, [Entity; 2], f32)> = Vec::new();
    for (person_entity, villager, person, visibility) in &people {
        let Some((doing, place)) = villager.doing() else {
            commands.entity(person_entity).remove::<ToolReachTarget>();
            continue;
        };
        if !villager.holding() || *visibility == Visibility::Hidden {
            commands.entity(person_entity).remove::<ToolReachTarget>();
            continue;
        }
        let tool = places[usize::from(place)]
            .tools
            .iter()
            .find(|tool| &tool.doing == doing);
        let Some(tool) = tool else {
            commands.entity(person_entity).remove::<ToolReachTarget>();
            continue;
        };
        if held.iter().any(|(_, thing, ..)| *thing == tool.thing) {
            continue;
        }
        let custom_socket = tool
            .socket
            .as_deref()
            .and_then(parse_socket)
            .and_then(|s| person.socket_entities.get(&s).copied());
        let hands = if let Some(sock) = custom_socket {
            [sock, sock]
        } else {
            let (Some(right), Some(left)) = (
                person.socket_entities.get(&SocketId::HandGripR),
                person.socket_entities.get(&SocketId::HandGripL),
            ) else {
                continue;
            };
            let both = grip.of(&tool.thing, Some(tool)).both_hands;
            near_and_far(both, villager.far_hand(), *right, *left)
        };
        held.push((person_entity, &tool.thing, hands, villager.grasp()));
    }
    let tool_of = |id: &str| {
        places
            .iter()
            .flat_map(|place| &place.tools)
            .find(|tool| tool.thing == id)
    };
    let tools: Vec<(
        Entity,
        Entity,
        Option<(Entity, [Entity; 2], f32)>,
        Option<Transform>,
    )> = world
        .p1()
        .iter()
        .filter(|(_, thing, ..)| tool_of(&thing.id).is_some())
        .map(|(entity, thing, transform, parent, lay)| {
            let hand = held
                .iter()
                .find(|(_, id, ..)| *id == thing.id)
                .map(|&(holder, _, hands, grasp)| (holder, hands, grasp));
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
        let Some((_, [near, far], _)) = hands else {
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
        let Some((holder, _, grasp)) = hand else {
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
        let world_tf = on_the_way(&lying, &in_hands, grasp);
        *transform = world_tf.reparented_to(building);

        // Emit an Arm IK reach target while picking up or setting down the tool.
        if grasp > 0.0 && grasp < 0.99 {
            let grip_world = lying.transform_point(held_by.at);
            let reach_weight = (1.0 - (2.0 * grasp - 1.0).abs()).clamp(0.0, 1.0);
            commands.entity(holder).insert(ToolReachTarget {
                world_pos: grip_world,
                weight: reach_weight,
            });
        } else {
            commands.entity(holder).remove::<ToolReachTarget>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_for_two_hands_runs_through_both_with_its_head_past_the_far_one() {
        let near = GlobalTransform::from_xyz(0.1, 1.2, 0.2);
        let far = Vec3::new(-0.2, 0.7, 0.6);
        let grip = Grip {
            at: Vec3::new(0.31, 0.015, 0.175),
            both_hands: true,
        };
        let rake = in_hands(grip, &near, far);
        let held = rake.transform_point(grip.at);
        assert!(held.distance(near.translation()) < 1e-4);
        let handle = rake.rotation * Vec3::NEG_X;
        let to_far = far - near.translation();
        assert!(to_far.cross(handle).length() < 1e-4);
        assert!(to_far.dot(handle) > 0.0);
        let tines = rake.transform_point(Vec3::new(-0.73, 0.0, 0.175));
        let top = rake.transform_point(Vec3::new(0.73, 0.0, 0.175));
        assert!(tines.y < top.y);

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
