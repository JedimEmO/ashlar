//! Striking, breaking, and the shards' settle.
//!
//! A left click strikes what the crosshair is on, if it is breakable and
//! within [`STRIKE_REACH`]. A crate takes [`STRIKES_DEFAULT`] strikes and the
//! loose wall takes what its row says. The last strike asks the plugin to
//! break the element, and with it every breakable of the same root resting
//! on it, so a crate never floats over the one that broke beneath it. What a
//! broken container held goes straight into the inventory.
//!
//! The settle is not physics. Each shard flies off with a seeded speed and
//! spin, falls at the walker's gravity, and comes down on whatever a ray
//! straight down from its centre meets: it bounces once and then rests with
//! its lowest point on that support. Shards do not collide with each other or
//! with the walker, and any shard still moving after [`SETTLE_FREEZE`]
//! seconds stops where it is. The seeds are FNV hashes of the placement's
//! state key and the shard's index, so a break looks the same every time.
//! The flight moves in fixed [`SETTLE_STEP`]s whatever the frame rate, so a
//! break rests the same way at 60 Hz, at 144 Hz and through a dropped frame.
//!
//! A root that respawns with remembered breaks is broken again, and its
//! shards are settled to rest in that frame, so the yard looks as you left
//! it.
use std::collections::{HashMap, HashSet};

use ashlar_bevy::prelude::{
    AshlarBreak, AshlarBreakables, AshlarBroken, AshlarColliders, AshlarShard, AshlarSpawned,
};
use bevy::prelude::*;

use super::{
    Broken, Containers, Inventory, PlaySet, Say, Stock, Target, ThingKey,
    items::listed,
    things::{CHEST, Placements, RowKind, contents, fnv, row, strikes},
};
use crate::{
    colliders::{Collisions, MouseLook, Player, WalkerGate},
    view::Kick,
    walk::{CollisionWorld, HitKind, WalkerSettings},
};

/// How far from the eye a strike reaches, metres.
pub const STRIKE_REACH: f32 = 2.0;

/// Seconds between two strikes.
pub const STRIKE_COOLDOWN: f32 = 0.45;

/// Strikes that break a breakable the table gives no count.
pub const STRIKES_DEFAULT: u8 = 2;

/// Radians a strike pitches the view down.
pub const STRIKE_KICK: f32 = 0.035;

/// Radians the strike that breaks pitches the view down.
pub const BREAK_KICK: f32 = 0.05;

/// How near one breakable's bottom must be to another's top for it to rest
/// on it, metres.
pub const RESTING_ON: f32 = 0.03;

/// A shard's outward speed from its element's centre, metres a second.
pub const SHARD_OUT: [f32; 2] = [0.6, 1.2];

/// A shard's upward speed, metres a second.
pub const SHARD_UP: [f32; 2] = [0.5, 1.5];

/// A shard's spin, radians a second.
pub const SHARD_SPIN: [f32; 2] = [2.0, 5.0];

/// What a bounce keeps of a shard's vertical speed, upward.
pub const BOUNCE: f32 = 0.3;

/// The slowest landing that bounces, metres a second; slower comes to rest.
pub const BOUNCE_FROM: f32 = 0.5;

/// Seconds after which a shard stops wherever it is.
pub const SETTLE_FREEZE: f32 = 2.5;

/// The step a shard's flight moves in, seconds, live and in a respawn's
/// re-break alike.
pub const SETTLE_STEP: f32 = 1.0 / 60.0;

/// The most steps a shard takes in one frame. A longer frame drops the rest
/// of its time, which delays the shards and does not move where they rest.
pub const SETTLE_CATCH_UP: u32 = 6;

/// How far below a shard's centre its support is looked for, metres.
const SUPPORT_DEPTH: f32 = 50.0;

/// Strikes so far, by root and `"<instance>/<element>"`, and when the last
/// strike landed. Forgotten when the root respawns.
#[derive(Resource, Clone, Debug, Default)]
pub struct Strikes {
    /// Strikes each element has taken.
    pub hits: HashMap<(Entity, String), u8>,
    /// Seconds since startup of the last strike.
    pub last: Option<f64>,
}

/// Breaks asked for by a respawn, settled to rest at once when they arrive.
#[derive(Resource, Clone, Debug, Default)]
pub struct AtOnce(pub HashSet<(Entity, String)>);

/// A shard in flight.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Settling {
    /// World metres a second.
    pub velocity: Vec3,
    /// The world axis it spins about.
    pub axis: Vec3,
    /// Radians a second.
    pub spin: f32,
    /// Seconds since the break.
    pub age: f32,
    /// Times it has come down on its support.
    pub contacts: u8,
    /// Seconds of frames not yet spent in [`SETTLE_STEP`]s.
    pub banked: f32,
}

/// Breaks waiting for their shards to arrive in the world.
#[derive(Resource, Clone, Debug, Default)]
pub struct Arriving(pub Vec<(AshlarBroken, u8)>);

/// Registers the strike, the break, the settle and the respawn's re-break.
pub fn plugin(app: &mut App) {
    app.init_resource::<Strikes>()
        .init_resource::<AtOnce>()
        .init_resource::<Arriving>()
        .add_message::<AshlarBreak>()
        .add_message::<AshlarBroken>()
        .add_message::<Kick>()
        .add_systems(
            Update,
            (
                strike.in_set(PlaySet::Act),
                (rebreak, start_settle, settle)
                    .chain()
                    .in_set(PlaySet::Tick),
            ),
        );
}

/// Strike the target on a left click, and break it on its last strike.
#[allow(
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn strike(
    time: Res<Time>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    look: Option<Res<MouseLook>>,
    gate: Option<Res<WalkerGate>>,
    target: Res<Target>,
    players: Query<&Player>,
    placements: Placements,
    roots: Query<(&AshlarBreakables, Option<&AshlarColliders>)>,
    mut strikes_taken: ResMut<Strikes>,
    mut broken: ResMut<Broken>,
    mut containers: ResMut<Containers>,
    mut inventory: ResMut<Inventory>,
    mut breaks: MessageWriter<AshlarBreak>,
    mut kicks: MessageWriter<Kick>,
    mut say: MessageWriter<Say>,
) {
    let clicked = buttons
        .as_ref()
        .is_some_and(|buttons| buttons.just_pressed(MouseButton::Left));
    let captured = look.is_some_and(|look| look.captured);
    let frozen = gate.is_some_and(|gate| gate.frozen);
    let in_control = players
        .iter()
        .all(|player| player.controlled && !player.flying);
    if !(clicked && captured && !frozen && in_control) {
        return;
    }
    let Some(aimed) = target
        .0
        .as_ref()
        .filter(|aimed| aimed.thing.strike && aimed.distance <= STRIKE_REACH)
    else {
        return;
    };
    let now = time.elapsed_secs_f64();
    if strikes_taken
        .last
        .is_some_and(|last| now - last < f64::from(STRIKE_COOLDOWN))
    {
        return;
    }
    strikes_taken.last = Some(now);
    let thing = &aimed.thing;
    let root = aimed.entity;
    let element = format!("{}/{}", thing.key.instance, thing.key.part);
    let hits = strikes_taken
        .hits
        .entry((root, element.clone()))
        .or_insert(0);
    *hits += 1;
    let name = thing.name.to_lowercase();
    if *hits < strikes(&thing.key) {
        kicks.write(Kick { pitch: STRIKE_KICK });
        say.write(Say(format!("The {name} cracks.")));
        return;
    }
    kicks.write(Kick { pitch: BREAK_KICK });
    say.write(Say(format!("The {name} bursts apart.")));
    let Some(placement) = placements.of(root) else {
        return;
    };
    let Ok((breakables, colliders)) = roots.get(root) else {
        return;
    };
    let chain = colliders.map_or_else(
        || vec![element.clone()],
        |colliders| stack_on(&element, &breakables.intact, colliders),
    );
    let mut gathered = Stock::default();
    for each in chain {
        strikes_taken.hits.remove(&(root, each.clone()));
        let Some((instance, part)) = each.split_once('/') else {
            continue;
        };
        let state = placement.state(instance);
        broken.0.insert(format!("{state}/{part}"));
        breaks.write(AshlarBreak {
            building: root,
            element: each.clone(),
        });
        let key = ThingKey {
            structure: placement.structure.clone(),
            instance: instance.to_owned(),
            part: part.to_owned(),
        };
        let holds =
            part == CHEST || matches!(row(&key).map(|row| row.kind), Some(RowKind::Container(_)));
        if holds {
            let mut stock = containers
                .0
                .remove(&state)
                .unwrap_or_else(|| contents(&state, &key));
            for (id, count) in stock.drain() {
                gathered.add(id, count);
            }
            containers.0.insert(state, Stock::default());
        }
    }
    if !gathered.is_empty() {
        for &(id, count) in &gathered.0 {
            inventory.0.add(id, count);
        }
        say.write(Say(format!("You gather: {}.", listed(&gathered.0))));
    }
}

/// `element` and every intact breakable resting on it, or on one resting on
/// it, by their proxies in the root's frame: a bottom within [`RESTING_ON`]
/// of a top, over boxes that overlap in `x` and `z`.
#[must_use]
pub fn stack_on(
    element: &str,
    intact: &std::collections::BTreeSet<String>,
    colliders: &AshlarColliders,
) -> Vec<String> {
    let bounds = |of: &str| {
        let mut points = colliders
            .parts
            .iter()
            .filter(|part| format!("{}/{}", part.instance, part.element) == of)
            .flat_map(|part| part.vertices.iter().copied())
            .peekable();
        points.peek()?;
        let (min, max) = points.fold((Vec3::MAX, Vec3::MIN), |(min, max), p| {
            (min.min(p), max.max(p))
        });
        Some((min, max))
    };
    let mut chain = vec![element.to_owned()];
    let mut grew = true;
    while grew {
        grew = false;
        for upper in intact {
            if chain.contains(upper) {
                continue;
            }
            let Some((low, high)) = bounds(upper) else {
                continue;
            };
            let rests = chain.iter().any(|lower| {
                bounds(lower).is_some_and(|(min, max)| {
                    (low.y - max.y).abs() <= RESTING_ON
                        && low.x < max.x
                        && high.x > min.x
                        && low.z < max.z
                        && high.z > min.z
                })
            });
            if rests {
                chain.push(upper.clone());
                grew = true;
            }
        }
    }
    chain
}

/// Break again what was broken in a root that has just respawned, and forget
/// the strikes its elements had taken.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn rebreak(
    spawned: Query<(Entity, &AshlarBreakables), Added<AshlarSpawned>>,
    placements: Placements,
    broken: Res<Broken>,
    mut strikes_taken: ResMut<Strikes>,
    mut at_once: ResMut<AtOnce>,
    mut breaks: MessageWriter<AshlarBreak>,
) {
    for (root, breakables) in &spawned {
        strikes_taken.hits.retain(|(entity, _), _| *entity != root);
        let Some(placement) = placements.of(root) else {
            continue;
        };
        let prefix = format!("{}/", placement.at);
        for key in &broken.0 {
            let Some(element) = key.strip_prefix(&prefix) else {
                continue;
            };
            if breakables.intact.contains(element) {
                at_once.0.insert((root, element.to_owned()));
                breaks.write(AshlarBreak {
                    building: root,
                    element: element.to_owned(),
                });
            }
        }
    }
}

/// How many frames a break waits for its shards before it is dropped.
const ARRIVAL_FRAMES: u8 = 4;

/// Set each new break's shards flying, or, for a respawn's re-break, settle
/// them to rest at once.
///
/// The broken element's proxy leaves the collision world here, before the
/// first ray, rather than when the walker's colliders catch up later in the
/// frame: a shard's support must not be the crate it was part of.
#[allow(
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn start_settle(
    mut commands: Commands,
    mut messages: MessageReader<AshlarBroken>,
    mut arriving: ResMut<Arriving>,
    mut at_once: ResMut<AtOnce>,
    mut collisions: ResMut<Collisions>,
    placements: Placements,
    frames: Query<&GlobalTransform>,
    players: Query<&Player>,
    mut shards: Query<(&AshlarShard, &mut Transform)>,
) {
    arriving
        .0
        .extend(messages.read().map(|message| (message.clone(), 0)));
    if arriving.0.is_empty() {
        return;
    }
    let gravity = gravity(&players);
    for (message, _) in &arriving.0 {
        if let Some((instance, element)) = message.element.rsplit_once('/') {
            collisions
                .0
                .remove_element(message.building.to_bits(), instance, element);
        }
    }
    let waiting = std::mem::take(&mut arriving.0);
    for (message, frames_waited) in waiting {
        let here = message.shards.iter().all(|&shard| shards.contains(shard));
        let Ok(root) = frames.get(message.building) else {
            continue;
        };
        if !here {
            if frames_waited < ARRIVAL_FRAMES {
                arriving.0.push((message, frames_waited + 1));
            }
            continue;
        }
        let state = placements.of(message.building).map_or_else(
            || message.element.clone(),
            |placement| match message.element.split_once('/') {
                Some((instance, part)) => format!("{}/{part}", placement.state(instance)),
                None => message.element.clone(),
            },
        );
        let centres: Vec<Vec3> = message
            .shards
            .iter()
            .filter_map(|&shard| shards.get(shard).ok())
            .map(|(_, transform)| root.transform_point(transform.translation))
            .collect();
        #[allow(
            clippy::cast_precision_loss,
            reason = "an element breaks into a few dozen shards"
        )]
        let centre = centres.iter().copied().sum::<Vec3>() / centres.len().max(1) as f32;
        let now = at_once
            .0
            .remove(&(message.building, message.element.clone()));
        for &entity in &message.shards {
            let Ok((shard, mut transform)) = shards.get_mut(entity) else {
                continue;
            };
            let mut flight = launch(
                &state,
                shard.index,
                root.transform_point(transform.translation) - centre,
            );
            if now {
                while !settle_step(
                    &collisions.0,
                    root,
                    shard,
                    &mut transform,
                    &mut flight,
                    SETTLE_STEP,
                    gravity,
                ) {}
            } else {
                commands.entity(entity).insert(flight);
            }
        }
    }
}

/// A shard's flight, seeded by its break's state key and its index.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "24 bits of the hash as a fraction"
)]
pub fn launch(state: &str, index: u32, from_centre: Vec3) -> Settling {
    let mut seed = fnv(format!("{state}#{index}").as_bytes());
    let mut next = || {
        seed = fnv(&seed.to_le_bytes());
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    let between = |[low, high]: [f32; 2], unit: f32| low + (high - low) * unit;
    let flat = Vec3::new(from_centre.x, 0.0, from_centre.z);
    let outward = flat.try_normalize().unwrap_or_else(|| {
        let angle = next() * std::f32::consts::TAU;
        Vec3::new(angle.cos(), 0.0, angle.sin())
    });
    let out = between(SHARD_OUT, next());
    let up = between(SHARD_UP, next());
    let axis =
        Vec3::new(next() * 2.0 - 1.0, next() * 2.0 - 1.0, next() * 2.0 - 1.0).normalize_or(Vec3::Y);
    let spin = between(SHARD_SPIN, next());
    Settling {
        velocity: outward * out + Vec3::Y * up,
        axis,
        spin,
        age: 0.0,
        contacts: 0,
        banked: 0.0,
    }
}

/// The walker's gravity, which shards fall at.
fn gravity(players: &Query<&Player>) -> f32 {
    players
        .iter()
        .next()
        .map_or(WalkerSettings::default().gravity, |player| {
            player.settings.gravity
        })
}

/// Move every shard in flight on by this frame, in whole [`SETTLE_STEP`]s:
/// what is left over waits for the next frame, and past
/// [`SETTLE_CATCH_UP`] steps it is dropped.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn settle(
    mut commands: Commands,
    time: Res<Time>,
    collisions: Res<Collisions>,
    players: Query<&Player>,
    frames: Query<&GlobalTransform>,
    mut shards: Query<(
        Entity,
        &AshlarShard,
        &mut Transform,
        &ChildOf,
        &mut Settling,
    )>,
) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    let gravity = gravity(&players);
    for (entity, shard, mut transform, parent, mut flight) in &mut shards {
        let Ok(root) = frames.get(parent.parent()) else {
            continue;
        };
        flight.banked += dt;
        let mut steps = 0;
        // A microsecond's slack, so a 60 Hz frame that rounds a hair short
        // of the step still takes it.
        while flight.banked + 1e-6 >= SETTLE_STEP {
            if steps == SETTLE_CATCH_UP {
                flight.banked = 0.0;
                break;
            }
            flight.banked -= SETTLE_STEP;
            steps += 1;
            if settle_step(
                &collisions.0,
                root,
                shard,
                &mut transform,
                &mut flight,
                SETTLE_STEP,
                gravity,
            ) {
                commands.entity(entity).remove::<Settling>();
                break;
            }
        }
    }
}

/// One step of a shard's flight, in world space through its root's frame.
/// Answers whether it has come to rest.
#[must_use]
pub fn settle_step(
    world: &CollisionWorld,
    root: &GlobalTransform,
    shard: &AshlarShard,
    transform: &mut Transform,
    flight: &mut Settling,
    dt: f32,
    gravity: f32,
) -> bool {
    flight.age += dt;
    if flight.age >= SETTLE_FREEZE {
        return true;
    }
    let (_, root_turn, _) = root.to_scale_rotation_translation();
    let mut centre = root.transform_point(transform.translation);
    let mut turn = root_turn * transform.rotation;
    let (vy0, horizontal) = (
        flight.velocity.y,
        Vec3::new(flight.velocity.x, 0.0, flight.velocity.z),
    );
    let vy1 = (vy0 - gravity * dt).max(-30.0);
    centre += horizontal * dt + Vec3::Y * (f32::midpoint(vy0, vy1) * dt);
    flight.velocity.y = vy1;
    turn = (Quat::from_axis_angle(flight.axis, flight.spin * dt) * turn).normalize();
    // A ray that starts inside a shape (a shard flown into the next crate)
    // meets it at once; the terrain under it is the better guess then. The
    // ray's terrain hit is a few millimetres under the surface, so terrain is
    // read exactly.
    let support = world
        .cast_ray(centre, Vec3::NEG_Y, SUPPORT_DEPTH)
        .filter(|hit| hit.distance > 1e-3)
        .and_then(|hit| match hit.kind {
            HitKind::Terrain => world.ground_at(hit.point.x, hit.point.z),
            _ => Some(hit.point.y),
        })
        .or_else(|| world.ground_at(centre.x, centre.z));
    let lowest = shard
        .hull
        .iter()
        .map(|&p| (turn * p).y)
        .fold(f32::INFINITY, f32::min);
    let mut rested = false;
    if lowest.is_finite()
        && let Some(support) = support
        && centre.y + lowest <= support
    {
        centre.y = support - lowest;
        if flight.contacts == 0 && -vy1 >= BOUNCE_FROM {
            flight.velocity.y = -vy1 * BOUNCE;
            flight.spin *= 0.5;
            flight.contacts = 1;
        } else {
            flight.velocity = Vec3::ZERO;
            flight.spin = 0.0;
            rested = true;
        }
    }
    let inverse = root.affine().inverse();
    transform.translation = inverse.transform_point3(centre);
    transform.rotation = (root_turn.inverse() * turn).normalize();
    rested
}
