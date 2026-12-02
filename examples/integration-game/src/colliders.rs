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
//!
//! The player runs by default and walks while `Shift` is held; `Caps Lock`
//! keeps it walking. `Space` jumps. A game on top asks things of the walker
//! through three resources and nothing else: [`WalkerGate`] freezes it or
//! refuses a jump, [`MouseLook`] holds the mouse's speed and says whether the
//! cursor is captured, and [`Walker::events`](crate::walk::Walker::events)
//! says what the last step did. Once the world's manifest has loaded,
//! [`fence`] keeps the feet inside the squares its chunks cover.
use std::collections::{HashMap, HashSet};

use ashlar_bevy::{
    ashlar::{
        prop::PropCollider,
        scatter::{ScatterId, ScatterSolid},
    },
    prelude::{
        AshlarBroken, AshlarColliders, AshlarJoint, AshlarJointColliders, AshlarSpawnBeyond,
        AshlarSpawned, AshlarWorld, WorldManifestAsset,
    },
    scatter::{ScatterHidden, ScatterIndex},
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

    /// A player who will stand on a deck at `height` at `[x, z]`, facing
    /// `yaw`, once what the deck stands on has arrived: a place with no
    /// ground under it, as the station's. See [`landing`].
    #[must_use]
    pub fn on_deck(at: [f32; 2], yaw: f32, height: f32) -> Self {
        Self {
            land_at: Some(height),
            ..Self::at(at, yaw)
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

/// What the game asks of the walker. Absent or default, everything is allowed.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct WalkerGate {
    /// A panel or a rest: no look, no movement, the cursor free.
    pub frozen: bool,
    /// Whether `Space` may jump.
    pub jump: bool,
}

impl Default for WalkerGate {
    fn default() -> Self {
        Self {
            frozen: false,
            jump: true,
        }
    }
}

/// The mouse.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct MouseLook {
    /// Radians a pixel; 0.0022.
    pub sensitivity: f32,
    /// Whether moving the mouse forward looks down.
    pub invert_y: bool,
    /// Whether the cursor was captured at the start of this frame, so the
    /// click that captures it is not also a strike. Written only where there
    /// is a window.
    pub captured: bool,
}

impl Default for MouseLook {
    fn default() -> Self {
        Self {
            sensitivity: 0.0022,
            invert_y: false,
            captured: false,
        }
    }
}

/// The slowest and fastest mouse look, radians a pixel.
pub const SENSITIVITY: [f32; 2] = [0.0005, 0.01];

/// What one press of `-` or `=` divides or multiplies the mouse's speed by.
pub const SENSITIVITY_STEP: f32 = 1.1;

/// How the player moves when nothing is held.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gait {
    /// Walk rather than run, as if `Shift` were held.
    pub always_walk: bool,
}

/// Registers the collision world, the systems that fill it, the fence and
/// the player's movement.
pub fn plugin(app: &mut App) {
    app.init_resource::<Collisions>()
        .init_resource::<WalkerGate>()
        .init_resource::<MouseLook>()
        .init_resource::<Gait>()
        .add_systems(Update, (fence, drive_walker).chain())
        .init_resource::<ScatterTrunks>()
        .add_systems(
            PostUpdate,
            (collect_roots, collect_scatter, collect_joints)
                .chain()
                .after(TransformSystems::Propagate),
        );
}

/// On a root that collides with nothing: [`collect_roots`] passes it by. A
/// felled tree carries it while it falls and lies.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct NoCollision;

/// How far from the walker a scattered plant's solid is put in the
/// collision world, metres. The people who collide are within this.
pub const TRUNK_REACH: f32 = 96.0;

/// How far the walker moves before the plants in reach are asked for again,
/// metres. A plant is in the collision world this much before it is needed.
pub const TRUNK_STRIDE: f32 = 8.0;

/// The scattered plants whose solids are in the collision world.
///
/// A scattered tree has no entity, so its trunk is filed under an owner made
/// from its [`ScatterId`], and a ray's hit is turned back into the id here.
#[derive(Resource, Debug, Default)]
pub struct ScatterTrunks {
    /// The plant each owner stands for.
    owners: HashMap<Owner, ScatterId>,
    /// Where the walker stood, and the index's revision, when the plants in
    /// reach were last asked for.
    asked: Option<(Vec3, u64)>,
}

impl ScatterTrunks {
    /// The owner the plant `id` names is filed under: the top bit, which an
    /// entity's bits do not have set, over a hash of the id.
    #[must_use]
    pub fn owner(id: ScatterId) -> Owner {
        let mut h = id.stratum;
        for cell in id.cell {
            h = (h ^ cell.cast_unsigned()).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            h ^= h >> 29;
        }
        h | (1 << 63)
    }

    /// The scattered plant a ray's hit is on, if it is on one.
    #[must_use]
    pub fn plant(&self, owner: Owner) -> Option<ScatterId> {
        self.owners.get(&owner).copied()
    }

    /// How many plants have a solid in the collision world.
    #[must_use]
    pub fn len(&self) -> usize {
        self.owners.len()
    }

    /// Whether no plant has.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.owners.is_empty()
    }
}

/// Keep the solid of every scattered plant within [`TRUNK_REACH`] of the
/// walker in the collision world, and of no other and no hidden one.
///
/// It asks [`ScatterIndex::near`] when a chunk's plants came or went, when
/// [`ScatterHidden`] changed, and each time the walker has moved
/// [`TRUNK_STRIDE`], and not on the frames between. A game with a physics
/// engine does the same with the engine's colliders.
pub fn collect_scatter(
    mut collisions: ResMut<Collisions>,
    mut trunks: ResMut<ScatterTrunks>,
    index: Option<Res<ScatterIndex>>,
    hidden: Option<Res<ScatterHidden>>,
    players: Query<&Player>,
) {
    let (Some(index), Some(hidden)) = (index, hidden) else {
        return;
    };
    let Some(player) = players.iter().next() else {
        return;
    };
    let at = player.walker.feet;
    let fresh = trunks.asked.is_some_and(|(asked, revision)| {
        revision == index.revision() && asked.distance(at) < TRUNK_STRIDE
    });
    if fresh && !hidden.is_changed() {
        return;
    }
    trunks.asked = Some((at, index.revision()));
    let soft = player.settings.soft_sphere;
    let world = &mut collisions.0;
    let near = index.near(at, TRUNK_REACH + TRUNK_STRIDE, &hidden);
    let wanted: HashSet<Owner> = near
        .iter()
        .map(|plant| ScatterTrunks::owner(plant.id))
        .collect();
    trunks.owners.retain(|owner, _| {
        let keep = wanted.contains(owner);
        if !keep {
            world.remove(*owner);
        }
        keep
    });
    for plant in near {
        let owner = ScatterTrunks::owner(plant.id);
        if trunks.owners.insert(owner, plant.id).is_some() {
            continue;
        }
        let collider = match plant.solid() {
            ScatterSolid::Cylinder {
                base,
                radius,
                height,
            } => PropCollider::Cylinder {
                base,
                height,
                radius,
            },
            ScatterSolid::Sphere { center, radius } => PropCollider::Sphere { center, radius },
        };
        world.add_prop_collider(owner, &collider, bevy::math::Affine3A::IDENTITY, soft);
    }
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
        (
            Added<AshlarSpawned>,
            Without<AshlarSpawnBeyond>,
            Without<NoCollision>,
        ),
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

/// Moving shapes another module adds to each frame's, such as the people in the street:
/// each with the owner a ray reports. [`collect_joints`] puts them in with the joints'.
#[derive(Resource, Default)]
pub struct Bystanders(pub Vec<(Owner, Shape)>);

/// Place the proxies of every joint near the walker as this frame's moving
/// shapes, each owned by its joint entity's bits so a ray can say which joint
/// it met. A joint of a far root is skipped as its root is.
pub fn collect_joints(
    mut collisions: ResMut<Collisions>,
    players: Query<&Player>,
    joints: Query<(Entity, &GlobalTransform, &AshlarJointColliders, &ChildOf), With<AshlarJoint>>,
    far: Query<(), With<AshlarSpawnBeyond>>,
    bystanders: Option<Res<Bystanders>>,
) {
    let Some(player) = players.iter().next() else {
        collisions.0.set_moving(Vec::new());
        return;
    };
    let centre = player.walker.feet + Vec3::Y * (player.settings.height * 0.5);
    let mut moving = Vec::new();
    for (entity, transform, colliders, parent) in &joints {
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
            moving.push((owner(entity), Shape::Points(points.into())));
        }
    }
    if let Some(bystanders) = bystanders {
        moving.extend(bystanders.0.iter().cloned());
    }
    collisions.0.set_moving_owned(moving);
}

/// Set the collision world's limits from the loaded manifest, once: the box
/// of every chunk's square, so a walker cannot run or jump off the edge of
/// the world, where nothing lies below it and it would wait in the air.
///
/// The box is the chunks' bounds, not their union. That fences the
/// settlement exactly, since its chunks fill a full rectangle. A world with a
/// chunk missing from its rectangle, or an L-shaped one, leaves ground inside
/// the fence with no terrain under it, and a jump there hangs in the air.
pub fn fence(
    mut collisions: ResMut<Collisions>,
    worlds: Query<&AshlarWorld>,
    manifests: Option<Res<Assets<WorldManifestAsset>>>,
    mut done: Local<bool>,
) {
    if *done {
        return;
    }
    let Some(manifests) = manifests else {
        return;
    };
    let Some(manifest) = worlds
        .iter()
        .find_map(|world| manifests.get(&world.manifest))
    else {
        return;
    };
    let half = manifest.0.chunk_size * 0.5;
    let squares = manifest.0.chunks.iter().map(|chunk| {
        let [x, z] = chunk.center_xz;
        ([x - half, z - half], [x + half, z + half])
    });
    let mut limits: Option<[Vec2; 2]> = None;
    for (low, high) in squares {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a settlement a few hundred metres across fits an f32"
        )]
        let (low, high) = (
            Vec2::new(low[0] as f32, low[1] as f32),
            Vec2::new(high[0] as f32, high[1] as f32),
        );
        limits = Some(limits.map_or([low, high], |[min, max]| [min.min(low), max.max(high)]));
    }
    if let Some(limits) = limits {
        info!("the walker is fenced inside {} to {}", limits[0], limits[1]);
        collisions.0.set_limits(Some(limits));
        *done = true;
    }
}

/// How far over a deck a static shape may stand and still be what the deck
/// is, metres: a floor's top a hair above where the plan says.
pub const DECK_ABOVE: f32 = 0.05;

/// How far under a deck a static shape must reach for the feet to be put
/// down on it, metres: a slab under the floor's finish.
pub const DECK_BELOW: f32 = 0.5;

/// Where feet at `feet` waiting to land are put: `drop` metres over the
/// terrain under them, or the deck at `deck` if that is higher. Where no
/// terrain is loaded and a deck is asked for, the deck itself, once a static
/// shape stands in the column from [`DECK_BELOW`] under it to
/// [`DECK_ABOVE`] over it; a world whose ground is a hull has no height
/// field. `None` while nothing is there to land on.
#[must_use]
pub fn landing(world: &CollisionWorld, feet: Vec3, drop: f32, deck: Option<f32>) -> Option<f32> {
    if let Some(ground) = world.ground_at(feet.x, feet.z) {
        return Some(deck.map_or(ground + drop, |height| height.max(ground + drop)));
    }
    let height = deck?;
    world
        .anything_below(feet.x, height + DECK_ABOVE, feet.z, DECK_ABOVE + DECK_BELOW)
        .then_some(height)
}

/// The steepest the camera looks up or down, radians.
const STEEPEST: f32 = 1.45;

/// Metres a second the free camera flies, and with `Shift`.
const FLIGHT: [f32; 2] = [8.0, 24.0];

/// Grab the cursor for mouse look, or let it go.
fn grab(cursor: &mut CursorOptions, grabbed: bool) {
    if grabbed {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    } else {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    }
}

/// The keys, the mouse and the clock into a step of the walker, and the
/// walker into the player's and the camera's transforms.
///
/// While [`WalkerGate::frozen`] holds, the walker steps with no input, so it
/// slows to a stop, and the mouse neither looks nor captures. The cursor is
/// let go once as the gate freezes and grabbed again as it thaws.
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn drive_walker(
    time: Res<Time>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    motion: Option<Res<AccumulatedMouseMotion>>,
    collisions: Res<Collisions>,
    gate: Option<Res<WalkerGate>>,
    look: Option<ResMut<MouseLook>>,
    gait: Option<ResMut<Gait>>,
    mut players: Query<(&mut Player, &mut Transform), Without<SliceCamera>>,
    mut cameras: Query<&mut Transform, With<SliceCamera>>,
    mut cursors: Query<&mut CursorOptions, With<PrimaryWindow>>,
    mut was_frozen: Local<bool>,
    panels: Query<&bevy::picking::hover::Hovered, With<crate::panel::PanelRoot>>,
) {
    let held = |key: KeyCode| keys.as_ref().is_some_and(|keys| keys.pressed(key));
    let pressed = |key: KeyCode| keys.as_ref().is_some_and(|keys| keys.just_pressed(key));
    let gate = gate.as_deref().copied().unwrap_or_default();
    let mut look = look;
    let mut mouse = look.as_deref().copied().unwrap_or_default();
    let (freezes, thaws) = (gate.frozen && !*was_frozen, !gate.frozen && *was_frozen);
    *was_frozen = gate.frozen;
    let mut grabbed = false;
    let mut window = false;
    for mut cursor in &mut cursors {
        window = true;
        mouse.captured = cursor.grab_mode != CursorGrabMode::None;
        if freezes {
            grab(&mut cursor, false);
        } else if thaws {
            grab(&mut cursor, true);
        } else if !gate.frozen {
            // A click on the panel presses a button; anywhere else it
            // captures the mouse.
            if buttons
                .as_ref()
                .is_some_and(|b| b.just_pressed(MouseButton::Left))
                && !crate::panel::over_panel(&panels)
            {
                grab(&mut cursor, true);
            }
            if pressed(KeyCode::Escape) {
                grab(&mut cursor, false);
            }
        }
        grabbed |= cursor.grab_mode != CursorGrabMode::None;
    }
    if pressed(KeyCode::Minus) {
        mouse.sensitivity /= SENSITIVITY_STEP;
    }
    if pressed(KeyCode::Equal) {
        mouse.sensitivity *= SENSITIVITY_STEP;
    }
    mouse.sensitivity = mouse.sensitivity.clamp(SENSITIVITY[0], SENSITIVITY[1]);
    if let Some(look) = look.as_mut() {
        let captured = if window {
            mouse.captured
        } else {
            look.captured
        };
        look.set_if_neq(MouseLook { captured, ..mouse });
    }
    let mut gait = gait;
    if pressed(KeyCode::CapsLock)
        && let Some(gait) = gait.as_mut()
    {
        gait.always_walk = !gait.always_walk;
    }
    let always_walk = gait.as_deref().is_some_and(|gait| gait.always_walk);
    let dt = time.delta_secs();
    for (mut player, mut transform) in &mut players {
        let player = &mut *player;
        if let Some(drop) = player.landing
            && let Some(height) = landing(&collisions.0, player.walker.feet, drop, player.land_at)
        {
            player.walker.feet.y = height;
            player.land_at = None;
            player.walker.velocity = Vec3::ZERO;
            player.landing = None;
        }
        let mut input = WalkInput::default();
        let shift = held(KeyCode::ShiftLeft) || held(KeyCode::ShiftRight);
        if player.controlled && !gate.frozen {
            if grabbed && let Some(motion) = motion.as_ref() {
                let up = if mouse.invert_y { -1.0 } else { 1.0 };
                player.walker.yaw -= motion.delta.x * mouse.sensitivity;
                player.walker.pitch = (player.walker.pitch
                    - up * motion.delta.y * mouse.sensitivity)
                    .clamp(-STEEPEST, STEEPEST);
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
                run: !(shift || always_walk),
            };
            if pressed(KeyCode::KeyF) {
                player.flying = !player.flying;
                player.flight = player.walker.eye(&player.settings);
            }
            if !player.flying && gate.jump && pressed(KeyCode::Space) {
                player.walker.press_jump(&player.settings);
            }
        }
        if player.flying {
            let turn = Quat::from_euler(EulerRot::YXZ, player.walker.yaw, player.walker.pitch, 0.0);
            let rise = f32::from(u8::from(held(KeyCode::Space)))
                - f32::from(u8::from(held(KeyCode::KeyC)));
            let wish = turn * Vec3::new(input.right, 0.0, -input.forward) + Vec3::Y * rise;
            let speed = FLIGHT[usize::from(shift)];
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
