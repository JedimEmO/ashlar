//! The joints of a spawned building: a door, a gate, a sail or a banner that
//! moves while the rest of the building stands still.
//!
//! A cooked file lists one joint per placement and part joint
//! (`ashlar::CookedJoint`). [`AshlarPlugin`](crate::baked::AshlarPlugin)
//! spawns one entity for each under the building root, with [`AshlarJoint`]
//! on it and the joint's pieces, at every level of detail, as its children
//! with identity transforms. Their meshes are cooked in the joint's frame, so
//! the joint entity's [`Transform`] is all that moves them.
//!
//! Nothing here simulates anything. A driver moves [`AshlarJoint::position`]
//! toward [`AshlarJoint::target`] at [`AshlarJoint::speed`] and writes the
//! `Transform` from it; a game that wants a physics engine to swing a door
//! sets [`AshlarJoint::driven`] to `false`, builds the engine's joint from
//! [`AshlarJoint::physics`], and the driver reads the position back from
//! whatever the engine wrote. A swing is never moved on the CPU at all: the
//! surface shader sways its pieces in the wind.
//!
//! A hinge or a slider may shut portals while it stands at zero. The building
//! root carries [`AshlarShutPortals`], and the portal culler does not look
//! through a portal it says is shut.
//!
//! ```no_run
//! use ashlar_bevy::prelude::{AshlarJoint, AshlarJoints};
//! use bevy::prelude::*;
//!
//! fn use_door(
//!     keys: Res<ButtonInput<KeyCode>>,
//!     buildings: Query<&AshlarJoints>,
//!     mut joints: Query<&mut AshlarJoint>,
//! ) {
//!     if keys.just_pressed(KeyCode::KeyE) {
//!         for index in &buildings {
//!             if let Some(mut door) =
//!                 index.get("doors/front-door").and_then(|e| joints.get_mut(e).ok())
//!             {
//!                 door.toggle();
//!             }
//!         }
//!     }
//! }
//! ```
use std::{collections::BTreeMap, f32::consts::TAU, sync::Arc};

use ashlar::JointKind;
use bevy::prelude::*;

use crate::baked::AshlarCollider;

/// How far from zero, in radians, a hinge still counts as shut.
pub const SHUT_ANGLE: f32 = 0.02;
/// How far from zero, in metres, a slider still counts as shut.
pub const SHUT_OFFSET: f32 = 0.01;
/// The driver's speed for a spawned hinge, radians a second.
pub const HINGE_SPEED: f32 = 1.5;
/// The driver's speed for a spawned slider, metres a second.
pub const SLIDER_SPEED: f32 = 0.5;

/// On joint and shard entities: an entity under a building root whose
/// children are pieces.
///
/// The systems that walk a root's pieces (the portal culler, the level hold,
/// the base-height tags, a reload) walk the children of these too.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarNode;

/// One joint of one placement, on its own entity under the building root.
///
/// Its pieces, at every level of detail, are its children with identity
/// transforms, since their meshes are cooked in the joint's frame.
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility, AshlarNode)]
pub struct AshlarJoint {
    /// `"<instance>/<joint>"`, unique in its building.
    pub id: String,
    /// What the joint allows, as the recipe declared it.
    pub kind: JointKind,
    /// The transform at position zero, in the building's frame.
    pub rest: Transform,
    /// Radians for a hinge or a rotor, metres for a slider. Always zero for a
    /// swing.
    pub position: f32,
    /// Where the driver moves `position` to. A rotor and a swing ignore it.
    pub target: f32,
    /// For a hinge or a slider, how fast the driver moves, never negative.
    /// For a rotor, its signed spin in radians a second.
    pub speed: f32,
    /// `true`: the driver writes `Transform` from `position`. `false`:
    /// something else (a physics engine) writes `Transform`, and the driver
    /// reads `position` back from it.
    pub driven: bool,
    /// Indices into [`AshlarSpaces::portals`](crate::baked::AshlarSpaces::portals)
    /// this joint shuts while it stands at zero.
    pub closes: Vec<usize>,
}

/// A recipe's `f64` as the `f32` the render layer deals in.
#[allow(
    clippy::cast_possible_truncation,
    reason = "joint limits and speeds are authored a few decimals long"
)]
pub(crate) fn single(value: f64) -> f32 {
    value as f32
}

/// The joint frame's axis a kind moves about or along: +X for a swing, the
/// rod it hangs from.
fn local_axis(kind: &JointKind) -> Vec3 {
    match *kind {
        JointKind::Hinge { axis, .. }
        | JointKind::Slider { axis, .. }
        | JointKind::Rotor { axis, .. } => axis.unit().as_vec3(),
        _ => Vec3::X,
    }
}

/// The motion at `position` in the joint's frame, as
/// [`JointKind::motion`] says it in `f64`.
fn motion(kind: &JointKind, position: f32) -> Transform {
    match *kind {
        JointKind::Hinge { .. } | JointKind::Rotor { .. } => {
            Transform::from_rotation(Quat::from_axis_angle(local_axis(kind), position))
        }
        JointKind::Slider { .. } => Transform::from_translation(local_axis(kind) * position),
        _ => Transform::IDENTITY,
    }
}

/// An angle in `[0, 2π)`. `rem_euclid` can round a tiny negative angle up to
/// 2π itself, which is not in it.
fn wrapped(angle: f32) -> f32 {
    let turned = angle.rem_euclid(TAU);
    if turned >= TAU { 0.0 } else { turned }
}

impl AshlarJoint {
    /// Target the open limit: the limit farther from zero, `limits[1]` on a
    /// tie. Does nothing to a rotor or a swing.
    pub fn open(&mut self) {
        if let Some([low, high]) = self.limits() {
            self.target = if low.abs() > high.abs() { low } else { high };
        }
    }

    /// Target zero, where a hinge or a slider is shut.
    pub fn close(&mut self) {
        self.target = 0.0;
    }

    /// Open if the target is zero, close otherwise.
    pub fn toggle(&mut self) {
        if self.target == 0.0 {
            self.open();
        } else {
            self.close();
        }
    }

    /// Target `position`, clamped to the limits.
    pub fn set_target(&mut self, position: f32) {
        self.target = match self.limits() {
            Some([low, high]) => position.clamp(low, high),
            None => position,
        };
    }

    /// Whether a hinge stands within [`SHUT_ANGLE`] of zero, or a slider
    /// within [`SHUT_OFFSET`]. Always `false` for a rotor and a swing, which
    /// shut nothing.
    #[must_use]
    pub fn is_shut(&self) -> bool {
        match self.kind {
            JointKind::Hinge { .. } => self.position.abs() <= SHUT_ANGLE,
            JointKind::Slider { .. } => self.position.abs() <= SHUT_OFFSET,
            _ => false,
        }
    }

    /// For a hinge or a slider, whether `position` has not reached `target`;
    /// for a rotor, whether it spins at all. A swing never moves on the CPU.
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "the driver lands on the target exactly, so a joint that has arrived compares equal"
    )]
    pub fn is_moving(&self) -> bool {
        match self.kind {
            JointKind::Hinge { .. } | JointKind::Slider { .. } => self.position != self.target,
            JointKind::Rotor { .. } => self.speed != 0.0,
            _ => false,
        }
    }

    /// The least and greatest position of a hinge (radians) or a slider
    /// (metres); `None` for a rotor or a swing.
    #[must_use]
    pub fn limits(&self) -> Option<[f32; 2]> {
        self.kind.limits().map(|limits| limits.map(single))
    }

    /// Where the joint entity stands at `position`, in the building's frame:
    /// `rest ∘ motion(position)`.
    #[must_use]
    pub fn transform_at(&self, position: f32) -> Transform {
        self.rest.mul_transform(motion(&self.kind, position))
    }

    /// What a physics crate needs to build this joint between the building's
    /// static body and a body on the joint entity, in the building's frame.
    #[must_use]
    pub fn physics(&self) -> AshlarJointPhysics {
        let kind = match self.kind {
            JointKind::Hinge { .. } => AshlarJointPhysicsKind::Revolute,
            JointKind::Slider { .. } => AshlarJointPhysicsKind::Prismatic,
            JointKind::Rotor { .. } => AshlarJointPhysicsKind::Motor,
            _ => AshlarJointPhysicsKind::None,
        };
        AshlarJointPhysics {
            kind,
            anchor: self.rest.translation,
            axis: (self.rest.rotation * local_axis(&self.kind)).normalize_or(Vec3::Y),
            limits: self.limits(),
            motor_speed: matches!(kind, AshlarJointPhysicsKind::Motor).then_some(self.speed),
        }
    }

    /// The position `transform` stands at, read about the rest axis: the
    /// twist of its rotation for a hinge or a rotor, the offset of its
    /// translation along the axis for a slider. `None` for a swing.
    ///
    /// A transform knocked off the axis (a physics engine's solver drifts) is
    /// read by its swing-twist decomposition, so the tilt is ignored.
    fn read_position(&self, transform: &Transform) -> Option<f32> {
        let axis = local_axis(&self.kind);
        match self.kind {
            JointKind::Hinge { .. } | JointKind::Rotor { .. } => {
                let turned = self.rest.rotation.inverse() * transform.rotation;
                let twist = 2.0
                    * Vec3::new(turned.x, turned.y, turned.z)
                        .dot(axis)
                        .atan2(turned.w);
                // Into (-π, π], then onto the turn of it the limits allow.
                let angle = (twist + std::f32::consts::PI).rem_euclid(TAU) - std::f32::consts::PI;
                Some(match self.limits() {
                    Some([low, high]) => [angle, angle - TAU, angle + TAU]
                        .into_iter()
                        .min_by(|a, b| {
                            let outside = |x: f32| (low - x).max(x - high).max(0.0);
                            outside(*a).total_cmp(&outside(*b))
                        })
                        .unwrap_or(angle),
                    None => wrapped(angle),
                })
            }
            JointKind::Slider { .. } => Some(
                (self.rest.rotation.inverse() * (transform.translation - self.rest.translation))
                    .dot(axis),
            ),
            _ => None,
        }
    }

    /// Where the driver puts a driven joint after `seconds`.
    fn driven_position(&self, seconds: f32) -> f32 {
        match self.kind {
            JointKind::Hinge { .. } | JointKind::Slider { .. } => {
                let target = match self.limits() {
                    Some([low, high]) => self.target.clamp(low, high),
                    None => self.target,
                };
                let step = self.speed.max(0.0) * seconds;
                let gap = target - self.position;
                if gap.abs() <= step {
                    target
                } else {
                    self.position + step.copysign(gap)
                }
            }
            JointKind::Rotor { .. } => wrapped(self.position + self.speed * seconds),
            _ => 0.0,
        }
    }
}

/// The kind of joint a physics crate builds for an [`AshlarJoint`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AshlarJointPhysicsKind {
    /// A hinge: a revolute joint with angle limits.
    Revolute,
    /// A slider: a prismatic joint with distance limits.
    Prismatic,
    /// A rotor: a revolute joint with no limits and a velocity motor.
    Motor,
    /// A swing: nothing to simulate.
    None,
}

/// What a physics crate needs to build a joint between the building's static
/// body and a body on the joint entity. No physics crate is a dependency; this
/// is the plain data such a crate's joint is built from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AshlarJointPhysics {
    /// Which joint to build.
    pub kind: AshlarJointPhysicsKind,
    /// The pivot, in the building's frame.
    pub anchor: Vec3,
    /// The unit axis, in the building's frame.
    pub axis: Vec3,
    /// Radians for a revolute joint, metres for a prismatic one.
    pub limits: Option<[f32; 2]>,
    /// A motor's target speed, radians a second.
    pub motor_speed: Option<f32>,
}

/// On the building root: every joint entity by [`AshlarJoint::id`].
#[derive(Component, Clone, Debug, Default)]
pub struct AshlarJoints(BTreeMap<String, Entity>);

impl AshlarJoints {
    pub(crate) fn new(joints: BTreeMap<String, Entity>) -> Self {
        Self(joints)
    }

    /// The joint entity `id` names, `"<instance>/<joint>"`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<Entity> {
        self.0.get(id).copied()
    }

    /// Every joint, by id.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Entity)> {
        self.0.iter().map(|(id, entity)| (id.as_str(), *entity))
    }
}

/// On a joint entity: the collision proxies of its elements, in the joint's
/// own frame, so a collider built on the joint entity moves with it.
///
/// Shared between every spawn of one cooked asset. These proxies are not in
/// [`AshlarColliders`](crate::baked::AshlarColliders), which holds what
/// stands still.
#[derive(Component, Clone, Debug)]
pub struct AshlarJointColliders(pub Arc<[AshlarCollider]>);

/// On the building root: which of
/// [`AshlarSpaces::portals`](crate::baked::AshlarSpaces::portals) are shut now.
///
/// A portal is shut while every joint that names it is shut, so a double door
/// opens its doorway when either leaf opens. A portal no joint names is never
/// shut.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct AshlarShutPortals(pub Vec<bool>);

impl AshlarShutPortals {
    /// Whether portal `portal` is shut; `false` for one out of range.
    #[must_use]
    pub fn is_shut(&self, portal: usize) -> bool {
        self.0.get(portal).copied().unwrap_or(false)
    }
}

/// Sent when a joint becomes shut or stops being shut.
#[derive(Message, Clone, Debug)]
pub struct AshlarJointChanged {
    /// The building root.
    pub building: Entity,
    /// The joint entity.
    pub joint: Entity,
    /// Whether it is shut now.
    pub shut: bool,
}

/// Whether a joint was shut when [`shut_portals`] last looked, so it can say
/// when that changes.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct WasShut(pub(crate) bool);

/// Which portals `joints` shut, over `count` portals.
pub(crate) fn shut_by<'a>(
    count: usize,
    joints: impl IntoIterator<Item = &'a AshlarJoint>,
) -> AshlarShutPortals {
    let mut named = vec![false; count];
    let mut all_shut = vec![true; count];
    for joint in joints {
        let shut = joint.is_shut();
        for &portal in joint.closes.iter().filter(|&&portal| portal < count) {
            named[portal] = true;
            all_shut[portal] &= shut;
        }
    }
    AshlarShutPortals(
        named
            .into_iter()
            .zip(all_shut)
            .map(|(named, shut)| named && shut)
            .collect(),
    )
}

/// Moves each driven joint's position toward its target and writes its
/// `Transform`; reads an undriven joint's position back from its `Transform`.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
pub(crate) fn drive_joints(time: Res<Time>, mut joints: Query<(&mut AshlarJoint, &mut Transform)>) {
    let seconds = time.delta_secs();
    for (mut joint, mut transform) in &mut joints {
        if joint.driven {
            // Compared as bits so a joint at rest is never marked changed.
            let next = joint.driven_position(seconds);
            if next.to_bits() != joint.position.to_bits() {
                joint.position = next;
            }
            let wanted = joint.transform_at(joint.position);
            transform.set_if_neq(wanted);
        } else if let Some(read) = joint.read_position(&transform)
            && read.to_bits() != joint.position.to_bits()
        {
            joint.position = read;
        }
    }
}

/// Writes each root's [`AshlarShutPortals`] from its joints, and sends an
/// [`AshlarJointChanged`] for each joint that became shut or open.
pub(crate) fn shut_portals(
    mut commands: Commands,
    mut roots: Query<(Entity, &AshlarJoints, &mut AshlarShutPortals)>,
    mut joints: Query<(&AshlarJoint, Option<&mut WasShut>)>,
    mut changed: MessageWriter<AshlarJointChanged>,
) {
    for (building, index, mut portals) in &mut roots {
        let mut seen = Vec::new();
        for (_, entity) in index.iter() {
            let Ok((joint, was)) = joints.get_mut(entity) else {
                continue;
            };
            let shut = joint.is_shut();
            match was {
                Some(mut was) if was.0 != shut => {
                    was.0 = shut;
                    changed.write(AshlarJointChanged {
                        building,
                        joint: entity,
                        shut,
                    });
                }
                Some(_) => {}
                None => {
                    commands.entity(entity).try_insert(WasShut(shut));
                }
            }
            seen.push(entity);
        }
        let now = shut_by(
            portals.0.len(),
            seen.iter()
                .filter_map(|&entity| joints.get(entity).ok().map(|(joint, _)| joint)),
        );
        portals.set_if_neq(now);
    }
}
