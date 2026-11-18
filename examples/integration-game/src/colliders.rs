//! The walker in the ECS: what it collides with, and the player who moves it.
//!
//! [`walk`](crate::walk) is plain arithmetic; this is the adapter that feeds
//! it what the plugin spawns. A building root that has spawned hands its
//! static proxies and root colliders to the [`Collisions`] world once, placed
//! by its `GlobalTransform`, and takes them out when it goes. A root of a far
//! chunk (`AshlarSpawnBeyond`) adds nothing: it is at least 80 m away, and the
//! near self that replaces it brings its own. A joint moves, so its proxies
//! are placed again every frame, and only for the joints within 8 m of the
//! walker, since nothing farther can touch it.
//!
//! A game that has a physics engine reads the same components and builds the
//! engine's colliders from them instead.
use ashlar_bevy::prelude::{
    AshlarBroken, AshlarColliders, AshlarJoint, AshlarJointColliders, AshlarSpawnBeyond,
    AshlarSpawned,
};
use bevy::{
    input::mouse::AccumulatedMouseMotion,
    prelude::*,
    transform::TransformSystems,
    window::{CursorGrabMode, CursorOptions, PrimaryWindow},
};

use crate::{
    SliceCamera,
    walk::{CollisionWorld, Owner, Shape, WalkInput, Walker, WalkerSettings},
};

/// Everything the walker collides with.
#[derive(Resource, Default)]
pub struct Collisions(pub CollisionWorld);

/// The player: the walker, and the free camera that leaves it behind.
#[derive(Component, Clone, Debug)]
pub struct Player {
    /// The capsule.
    pub walker: Walker,
    /// How it moves.
    pub settings: WalkerSettings,
    /// Where to put the feet once ground arrives under them: this many metres
    /// above the terrain. `None` once placed.
    pub landing: Option<f32>,
    /// Or at least this high, for a deck that stands above the terrain.
    pub land_at: Option<f32>,
    /// Metres the camera stands above the eye, for a view from above.
    pub lift: f32,
    /// Whether the camera flies free of the walker, which stays where it was.
    pub flying: bool,
    /// The free camera's position while flying.
    pub flight: Vec3,
    /// Whether keys and the mouse move the player at all.
    pub controlled: bool,
}

impl Player {
    /// A player who will stand on the ground at `[x, z]`, facing `yaw`, once
    /// the ground there has arrived.
    #[must_use]
    pub fn at(at: [f32; 2], yaw: f32) -> Self {
        Self {
            walker: Walker::new(Vec3::new(at[0], 0.0, at[1]), yaw),
            settings: WalkerSettings::default(),
            landing: Some(0.5),
            land_at: None,
            lift: 0.0,
            flying: false,
            flight: Vec3::ZERO,
            controlled: true,
        }
    }

    /// Move the player to `[x, z]`, dropped from `drop` metres above the
    /// terrain once it is there, looking along `yaw` and `pitch`.
    pub fn place(&mut self, at: [f32; 2], yaw: f32, pitch: f32, drop: f32) {
        self.walker = Walker::new(Vec3::new(at[0], 0.0, at[1]), yaw);
        self.walker.pitch = pitch;
        self.landing = Some(drop);
        self.land_at = None;
        self.flying = false;
    }

    /// Where the camera is.
    #[must_use]
    pub fn camera(&self) -> Transform {
        let eye = if self.flying {
            self.flight
        } else {
            self.walker.eye(&self.settings) + Vec3::Y * self.lift
        };
        Transform::from_translation(eye).with_rotation(Quat::from_euler(
            EulerRot::YXZ,
            self.walker.yaw,
            self.walker.pitch,
            0.0,
        ))
    }
}

/// Registers the collision world, the systems that fill it, and the player's
/// movement.
pub fn plugin(app: &mut App) {
    app.init_resource::<Collisions>()
        .add_systems(Update, drive_walker)
        .add_systems(
            PostUpdate,
            (collect_roots, collect_joints)
                .chain()
                .after(TransformSystems::Propagate),
        );
}

/// The owner a root's shapes are filed under.
fn owner(entity: Entity) -> Owner {
    entity.to_bits()
}

/// Add each root that has just spawned, and take out each that has gone or
/// respawns. A broken element's intact proxy goes with the break.
#[allow(clippy::type_complexity, reason = "a Bevy query")]
pub fn collect_roots(
    mut collisions: ResMut<Collisions>,
    spawned: Query<
        (Entity, &GlobalTransform, &AshlarColliders),
        (Added<AshlarSpawned>, Without<AshlarSpawnBeyond>),
    >,
    mut gone: RemovedComponents<AshlarSpawned>,
    mut broken: MessageReader<AshlarBroken>,
    players: Query<&Player>,
) {
    let world = &mut collisions.0;
    for entity in gone.read() {
        world.remove(owner(entity));
    }
    let soft = players
        .iter()
        .next()
        .map_or(WalkerSettings::default().soft_sphere, |p| {
            p.settings.soft_sphere
        });
    for (entity, transform, colliders) in &spawned {
        let at = transform.affine();
        world.remove(owner(entity));
        for proxy in colliders.parts.iter() {
            let points: Vec<Vec3> = proxy
                .vertices
                .iter()
                .map(|&p| at.transform_point3(p))
                .collect();
            world.add_element(
                owner(entity),
                Some((proxy.instance.clone(), proxy.element.clone())),
                Shape::Points(points.into()),
            );
        }
        for collider in colliders.root.iter() {
            world.add_prop_collider(owner(entity), collider, at, soft);
        }
    }
    for event in broken.read() {
        if let Some((instance, element)) = event.element.rsplit_once('/') {
            world.remove_element(owner(event.building), instance, element);
        }
    }
}

/// How near the walker a joint must be for its proxies to be placed this
/// frame, metres.
pub const JOINT_REACH: f32 = 8.0;

/// Place the proxies of every joint near the walker as this frame's moving
/// shapes. A joint of a far root is skipped as its root is.
pub fn collect_joints(
    mut collisions: ResMut<Collisions>,
    players: Query<&Player>,
    joints: Query<(&GlobalTransform, &AshlarJointColliders, &ChildOf), With<AshlarJoint>>,
    far: Query<(), With<AshlarSpawnBeyond>>,
) {
    let Some(player) = players.iter().next() else {
        collisions.0.set_moving(Vec::new());
        return;
    };
    let centre = player.walker.feet + Vec3::Y * (player.settings.height * 0.5);
    let mut moving = Vec::new();
    for (transform, colliders, parent) in &joints {
        if far.contains(parent.parent()) || transform.translation().distance(centre) > JOINT_REACH {
            continue;
        }
        let at = transform.affine();
        for proxy in colliders.0.iter() {
            let points: Vec<Vec3> = proxy
                .vertices
                .iter()
                .map(|&p| at.transform_point3(p))
                .collect();
            moving.push(Shape::Points(points.into()));
        }
    }
    collisions.0.set_moving(moving);
}

/// Mouse look, radians a pixel.
const LOOK: f32 = 0.002;

/// The steepest the camera looks up or down, radians.
const STEEPEST: f32 = 1.45;

/// Metres a second the free camera flies, and with `Shift`.
const FLIGHT: [f32; 2] = [8.0, 24.0];

/// The keys, the mouse and the clock into a step of the walker, and the
/// walker into the player's and the camera's transforms.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn drive_walker(
    time: Res<Time>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    motion: Option<Res<AccumulatedMouseMotion>>,
    collisions: Res<Collisions>,
    mut players: Query<(&mut Player, &mut Transform), Without<SliceCamera>>,
    mut cameras: Query<&mut Transform, With<SliceCamera>>,
    mut cursors: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    let held = |key: KeyCode| keys.as_ref().is_some_and(|keys| keys.pressed(key));
    let pressed = |key: KeyCode| keys.as_ref().is_some_and(|keys| keys.just_pressed(key));
    let mut grabbed = false;
    for mut cursor in &mut cursors {
        if buttons
            .as_ref()
            .is_some_and(|b| b.just_pressed(MouseButton::Left))
        {
            cursor.grab_mode = CursorGrabMode::Locked;
            cursor.visible = false;
        }
        if pressed(KeyCode::Escape) {
            cursor.grab_mode = CursorGrabMode::None;
            cursor.visible = true;
        }
        grabbed |= cursor.grab_mode != CursorGrabMode::None;
    }
    let dt = time.delta_secs();
    for (mut player, mut transform) in &mut players {
        let player = &mut *player;
        if let Some(drop) = player.landing
            && let Some(ground) = collisions
                .0
                .ground_at(player.walker.feet.x, player.walker.feet.z)
        {
            player.walker.feet.y = player
                .land_at
                .take()
                .map_or(ground + drop, |height| height.max(ground + drop));
            player.walker.velocity = Vec3::ZERO;
            player.landing = None;
        }
        let mut input = WalkInput::default();
        if player.controlled {
            if grabbed && let Some(motion) = motion.as_ref() {
                player.walker.yaw -= motion.delta.x * LOOK;
                player.walker.pitch =
                    (player.walker.pitch - motion.delta.y * LOOK).clamp(-STEEPEST, STEEPEST);
            }
            let axis = |plus: [KeyCode; 2], minus: [KeyCode; 2]| {
                f32::from(u8::from(plus.into_iter().any(held)))
                    - f32::from(u8::from(minus.into_iter().any(held)))
            };
            input = WalkInput {
                forward: axis(
                    [KeyCode::KeyW, KeyCode::ArrowUp],
                    [KeyCode::KeyS, KeyCode::ArrowDown],
                ),
                right: axis(
                    [KeyCode::KeyD, KeyCode::ArrowRight],
                    [KeyCode::KeyA, KeyCode::ArrowLeft],
                ),
                run: held(KeyCode::ShiftLeft) || held(KeyCode::ShiftRight),
            };
            if pressed(KeyCode::KeyF) {
                player.flying = !player.flying;
                player.flight = player.walker.eye(&player.settings);
            }
        }
        if player.flying {
            let turn = Quat::from_euler(EulerRot::YXZ, player.walker.yaw, player.walker.pitch, 0.0);
            let rise = f32::from(u8::from(held(KeyCode::Space)))
                - f32::from(u8::from(held(KeyCode::KeyC)));
            let wish = turn * Vec3::new(input.right, 0.0, -input.forward) + Vec3::Y * rise;
            let speed = FLIGHT[usize::from(input.run)];
            player.flight += wish.normalize_or_zero() * speed * dt;
            input = WalkInput::default();
        }
        if player.landing.is_none() {
            player
                .walker
                .step(&collisions.0, input, dt, &player.settings);
        }
        transform.translation = player.walker.feet;
        transform.rotation = Quat::from_rotation_y(player.walker.yaw);
        for mut camera in &mut cameras {
            *camera = player.camera();
        }
    }
}
