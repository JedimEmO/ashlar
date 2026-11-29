//! The tool of a villager's work, in their hands while they are at it, and the hands that
//! go down to it where it lies.

use ashlar_bevy::prelude::AshlarThing;
use ashlar_people_bevy::{
    AnimatePeople, AshlarPerson, DrivePeople, PersonAnimation, PersonClips, PersonReach, PersonRig,
    PersonSocket, PersonSpawned, Reach, SocketId, anim::Side, socket_named,
};
use bevy::{prelude::*, transform::helper::TransformHelper};

use crate::{GRASP, LifeSettings, VillageLife, Villager, brackets_for_table};

/// Where on a tool it is held, in the tool's own frame, and whether it takes two hands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    /// The point of the tool in the hand that holds it at its grip.
    pub at: Vec3,
    /// Whether the other hand holds it too, further down the handle.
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
/// The hands that bend for it go to it where it lies: as the clip that picks it up or puts
/// it down brings a hand within [`REACH_EASE`] seconds of its lowest, the arm is bent so the
/// hand's grip comes to the tool's, with a [`PersonReach`], and it is let go again as the
/// clip lifts the hand away. A tool for two hands has the other hand put on its handle too.
/// The tool goes from where it lies into the hands over [`GRASP`] seconds once a hand has
/// come down to it, as [`Villager::grasp`] says, and back over the ones before a hand comes
/// down to let it go.
///
/// A village's tool says where it is held. `grip`, when it is given, says so instead, by
/// the tool's id. A tool for two hands runs through both: the hand nearer the chest holds
/// it at its grip, and its head lies past the other, the hand the clip of the work works
/// furthest from the chest with ([`Villager::far_hand`]). A tool's handle has to lie along
/// its own `x` with the head at `-x`, as the kit's tools lie flat. One for one hand is in
/// the right hand, turned as its grip is. A tool the village hangs from a socket, a hip, the
/// back or one of a character's own such as `tail_tip`, is put there, and no hand reaches
/// for it.
///
/// [`Life::takes_tool`]: ashlar_people_life::Life::takes_tool
#[derive(Default)]
pub struct CarryToolsPlugin {
    /// Where the tool with this id is held, when not as the village says.
    pub grip: Option<fn(&str) -> Grip>,
}

impl Plugin for CarryToolsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ToolGrip(self.grip)).add_systems(
            Update,
            (
                reach_for_tools
                    .after(DrivePeople::Apply)
                    .before(AnimatePeople),
                carry_tools.after(DrivePeople::Apply).after(AnimatePeople),
            ),
        );
    }
}

/// How long before and after the hand is lowest the arm eases onto the tool and off it
/// again, in seconds of the clip.
pub const REACH_EASE: f32 = 0.45;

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

/// The socket a village names for a tool to hang from, by its name.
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

/// How far a hand is put on a tool at `time` into a clip whose hand is lowest at `lowest`:
/// all of the way from [`GRASP`] before the lowest to the lowest, which in either
/// direction of play is while the tool goes between the ground and the hand, and easing
/// to none over [`REACH_EASE`] either side.
#[must_use]
pub fn reach_weight(time: f32, lowest: f32) -> f32 {
    let off = if time < lowest - GRASP {
        lowest - GRASP - time
    } else {
        (time - lowest).max(0.0)
    };
    let x = (1.0 - off / REACH_EASE).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// On a villager reaching for a tool: the clip they reach in and when in it their hand is
/// lowest, measured once a clip.
#[derive(Component, Clone, Debug, PartialEq)]
struct Lowest {
    clip: String,
    at: f32,
}

/// Puts the hands of a villager who bends for their tool, or bends to put it down, on the
/// tool where it lies, by [`reach_weight`]: a [`PersonReach`] written before they are
/// posed, and taken away once nothing reaches.
#[allow(
    clippy::needless_pass_by_value,
    clippy::type_complexity,
    clippy::too_many_lines,
    reason = "a Bevy system's parameters are its inputs; one pass over each villager"
)]
fn reach_for_tools(
    mut commands: Commands,
    village: Res<VillageLife>,
    grip: Res<ToolGrip>,
    settings: Option<Res<LifeSettings>>,
    mut people: Query<
        (
            Entity,
            &Villager,
            &AshlarPerson,
            &Visibility,
            &PersonAnimation,
            (Option<&PersonClips>, Option<&PersonRig>),
            (Option<&mut PersonReach>, Option<&Lowest>),
        ),
        With<PersonSpawned>,
    >,
    things: Query<(Entity, &AshlarThing, &Transform, &ChildOf, Option<&Lay>)>,
    helper: TransformHelper,
) {
    let Some(life) = village.0.as_ref() else {
        return;
    };
    let places = &life.village().places;
    let table = &life.village().activities;
    // Whose hands each tool is in, so nobody else reaches for it.
    let held: Vec<(Entity, &str)> = people
        .iter()
        .filter(|(_, villager, ..)| villager.holding())
        .filter_map(|(entity, villager, ..)| {
            let (doing, place) = villager.doing()?;
            let tool = places[usize::from(place)]
                .tools
                .iter()
                .find(|tool| &tool.doing == doing)?;
            Some((entity, tool.thing.as_str()))
        })
        .collect();
    for (entity, villager, person, visibility, animation, (clips, rig), (reach, lowest)) in
        &mut people
    {
        let mut wanted = PersonReach::default();
        let tool = villager
            .doing()
            .filter(|_| *visibility != Visibility::Hidden)
            .and_then(|(doing, place)| {
                let tool = places[usize::from(place)]
                    .tools
                    .iter()
                    .find(|tool| &tool.doing == doing)?;
                Some((doing, tool))
            })
            .filter(|(_, tool)| tool.socket.is_none())
            .filter(|(_, tool)| {
                held.iter()
                    .all(|(holder, thing)| *holder == entity || *thing != tool.thing)
            });
        // Only the clips that bend for the tool reach for it.
        let bending = tool
            .zip(animation.clip.as_deref())
            .and_then(|((doing, _), clip)| {
                let bracket = match settings.as_ref().and_then(|settings| settings.brackets) {
                    Some(custom) => custom(table, doing, true),
                    None => brackets_for_table(table, doing, true),
                };
                [bracket.begin, bracket.end]
                    .into_iter()
                    .flatten()
                    .any(|played| played.clip == clip)
                    .then_some(clip)
            });
        if let (Some((_, tool)), Some(clip), Some(clips), Some(rig)) = (tool, bending, clips, rig) {
            let at = match lowest {
                Some(lowest) if lowest.clip == clip => lowest.at,
                _ => {
                    let at = clips
                        .0
                        .get(clip)
                        .map_or(0.0, |clip| clip.lowest_hand(&rig.0));
                    commands.entity(entity).try_insert(Lowest {
                        clip: clip.to_owned(),
                        at,
                    });
                    at
                }
            };
            let weight = reach_weight(animation.time, at);
            let lying = things
                .iter()
                .find(|(_, thing, ..)| thing.id == tool.thing)
                .and_then(|(_, _, transform, parent, lay)| {
                    let building = helper.compute_global_transform(parent.parent()).ok()?;
                    Some(building.mul_transform(lay.map_or(*transform, |lay| lay.0)))
                });
            let hands = (
                person.socket_entities.get(&SocketId::HandGripR),
                person.socket_entities.get(&SocketId::HandGripL),
            );
            if weight > 0.0
                && let (Some(lying), (Some(right), Some(left))) = (lying, hands)
            {
                let held_by = grip.of(&tool.thing, Some(tool));
                let [near, far] = near_and_far(
                    held_by.both_hands,
                    villager.far_hand(),
                    (Side::Right, *right),
                    (Side::Left, *left),
                );
                wanted.set(
                    near.0,
                    Some(Reach {
                        at: lying.transform_point(held_by.at),
                        weight,
                    }),
                );
                // The other hand goes on the handle as far down it from the grip as it is
                // from the near hand now.
                if held_by.both_hands
                    && let (Ok(near_at), Ok(far_at)) = (
                        helper.compute_global_transform(near.1),
                        helper.compute_global_transform(far.1),
                    )
                {
                    let apart = near_at.translation().distance(far_at.translation());
                    wanted.set(
                        far.0,
                        Some(Reach {
                            at: lying.transform_point(held_by.at + Vec3::NEG_X * apart),
                            weight,
                        }),
                    );
                }
            }
        }
        match reach {
            Some(mut reach) if wanted != PersonReach::default() => {
                reach.set_if_neq(wanted);
            }
            Some(_) => {
                commands
                    .entity(entity)
                    .try_remove::<(PersonReach, Lowest)>();
            }
            None if wanted != PersonReach::default() => {
                commands.entity(entity).try_insert(wanted);
            }
            None => {}
        }
    }
}

#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_lines,
    reason = "a Bevy system's parameters are its inputs; the tools, then the hands, then the \
              tools moved"
)]
fn carry_tools(
    mut commands: Commands,
    village: Res<VillageLife>,
    grip: Res<ToolGrip>,
    people: Query<(Entity, &Villager, &AshlarPerson, &Visibility), With<PersonSpawned>>,
    (children, sockets): (Query<&Children>, Query<&PersonSocket>),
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
    for (entity, villager, person, visibility) in &people {
        let Some((doing, place)) = villager.doing() else {
            continue;
        };
        if !villager.holding() || *visibility == Visibility::Hidden {
            continue;
        }
        let Some(tool) = places[usize::from(place)]
            .tools
            .iter()
            .find(|tool| &tool.doing == doing)
        else {
            continue;
        };
        if held.iter().any(|(thing, ..)| *thing == tool.thing) {
            continue;
        }
        // A standard socket by any of its names, or one of the character's own by its name.
        let socket = tool.socket.as_deref().and_then(|name| {
            parse_socket(name)
                .and_then(|socket| person.socket_entities.get(&socket).copied())
                .or_else(|| socket_named(entity, name, &children, &sockets))
        });
        let hands = if let Some(socket) = socket {
            [socket, socket]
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
        held.push((&tool.thing, hands, villager.grasp()));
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
        // The handle runs through the far hand, and on past it to the head.
        let handle = rake.rotation * Vec3::NEG_X;
        let to_far = far - near.translation();
        assert!(to_far.cross(handle).length() < 1e-4);
        assert!(to_far.dot(handle) > 0.0);
        let tines = rake.transform_point(Vec3::new(-0.73, 0.0, 0.175));
        let top = rake.transform_point(Vec3::new(0.73, 0.0, 0.175));
        assert!(tines.y < top.y);

        // A tool for one hand is turned as the hand's grip is.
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

    #[test]
    fn the_hand_is_on_the_tool_while_it_goes_between_the_ground_and_the_hand() {
        let lowest = 1.0;
        // Through the grasp, which runs before the lowest in the clip's own time whichever
        // way the clip plays, the hand is all the way on the tool.
        for time in [lowest - GRASP, lowest - GRASP * 0.5, lowest] {
            assert!((reach_weight(time, lowest) - 1.0).abs() < 1e-6, "{time}");
        }
        // It eases on and off, and is off the tool well before and after.
        let easing = reach_weight(lowest + REACH_EASE * 0.5, lowest);
        assert!(easing > 0.1 && easing < 0.9, "{easing}");
        let easing = reach_weight(lowest - GRASP - REACH_EASE * 0.5, lowest);
        assert!(easing > 0.1 && easing < 0.9, "{easing}");
        assert!(reach_weight(lowest + REACH_EASE, lowest) < 1e-6);
        assert!(reach_weight(lowest - GRASP - REACH_EASE, lowest) < 1e-6);
        // And it never jumps from one frame to the next.
        let mut was = reach_weight(0.0, lowest);
        for frame in 1..=180u8 {
            let now = reach_weight(f32::from(frame) / 60.0, lowest);
            assert!((now - was).abs() < 0.08, "frame {frame}: {was} to {now}");
            was = now;
        }
    }
}
