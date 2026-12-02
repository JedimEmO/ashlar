//! The station's devices: the airlock, the breaker, the bridge's card lock,
//! the lockers and the consoles.
//!
//! Everything here is named by the instance ids the content step writes
//! (`integration_content::station`), as the rest of the play layer is. Most of
//! it is a rule in [`things`](super::things) and the ordinary `E` of
//! [`target`](super::target): a hatch or a bulkhead is a door, a locker is a
//! container whose first door swings open while it is searched, a console is
//! read, the breaker's lever is a hinge that `E` throws, and the bridge's
//! bulkhead is a lock that wants [`KEYCARD`]. This module adds the parts the
//! door rule cannot say.
//!
//! **The airlock.** Its two doors, [`AIRLOCK_DOORS`], are never open
//! together, and `E` on either is refused. `E` on its cycle panel,
//! [`AIRLOCK_PANEL`], shuts whichever door is open. For [`CYCLE`] seconds the
//! beacon pulses amber at [`PULSE_HZ`] and the vents puff, each puff an
//! [`AirlockVent`] message beside a [`Say`] line, and then the other door
//! opens. A player who slipped out while it shut gets their own side's door
//! back rather than being shut out. The panel's button has no collision
//! proxy, so it is aimed at by where its placement stands: a crosshair ray
//! that passes within [`BUTTON_REACH`] of it, in front of whatever the ray
//! met, is on the button.
//!
//! **The breaker.** [`follow_breaker`] makes [`StationPower`] follow the
//! lever: thrown, the works and the hab go dark.
//!
//! **The card lock.** With the card carried, the bridge's bulkhead opens on
//! `E` like any door, and [`use_devices`] writes the lock open in
//! [`Locks`] as the reader takes the card.
//!
//! **Door panels.** A door's `panel` element works the door. The kit's
//! panels carry no proxy yet, so a hit on the door's frame at hand height,
//! [`HAND_HEIGHT`] over the deck, stands in for one.
use std::collections::BTreeMap;
use std::f32::consts::TAU;

use ashlar_bevy::{
    ashlar::CookedInstance,
    prelude::{
        AshlarBuilding, AshlarEffect, AshlarEmitter, AshlarJoint, BakedBuildingAsset,
        ParticleBlend, ParticleLight, ParticleSprite, SpawnShape,
    },
};
use bevy::prelude::*;

use super::{
    Act, Aimed, Inventory, ItemId, Locks, Panel, PanelKind, PlaySet, Say, Target, TextId, Thing,
    ThingKey,
    taking::OpenLid,
    target::USE_REACH,
    things::{Placement, Placements, lock},
};
use crate::{
    SliceCamera,
    colliders::{Collisions, Player},
    lights::{RoomFurniture, StationPower},
    place::Place,
};

/// The airlock's cycle panel: a placement, and its element `panel`.
pub const AIRLOCK_PANEL: &str = "airlock-panel";

/// Whether the placement `id` is one of the airlock's cycle panels:
/// [`AIRLOCK_PANEL`] by the inner door, or another named from it, as
/// `airlock-panel-outer` by the outer.
#[must_use]
pub fn is_airlock_panel(id: &str) -> bool {
    id.strip_prefix(AIRLOCK_PANEL)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}
/// The airlock's doors, inner (onto the dock) then outer (onto the collar).
pub const AIRLOCK_DOORS: [&str; 2] = ["door-airlock-inner", "door-airlock-outer"];
/// The amber beacon under the airlock's ceiling.
pub const AIRLOCK_BEACON: &str = "light-guide-airlock-1";
/// What every vent nozzle of the airlock's id starts with.
pub const AIRLOCK_VENT: &str = "vent-airlock-";
/// The works' breaker: a placement, its hinge [`BREAKER_JOINT`] from 0 (on)
/// to 1.2 rad (off).
pub const BREAKER: &str = "breaker-works";
/// The breaker's lever's joint.
pub const BREAKER_JOINT: &str = "breaker";
/// The card the bridge's bulkhead wants.
pub const KEYCARD: ItemId = "keycard-bridge";
/// The kind of a locker bank, `scifi:locker`.
pub const LOCKER: &str = "locker";
/// What a console placement's id starts with: `console-{room}-{n}`.
pub const CONSOLE: &str = "console-";
/// How long the airlock takes to cycle, seconds.
pub const CYCLE: f32 = 4.0;
/// How often the beacon pulses while it cycles, a second.
pub const PULSE_HZ: f32 = 1.0;
/// When in the cycle the vents puff, seconds after it starts.
pub const PUFFS: [f32; 2] = [0.0, 2.0];
/// The beacon's light at the top of a pulse, lumens, in the station's units
/// (a strip is 16,000).
pub const BEACON_LUMENS: f32 = 9_000.0;
/// How far the beacon's light reaches, metres.
pub const BEACON_RANGE: f32 = 5.0;
/// The beacon's amber, linear.
pub const BEACON_AMBER: [f32; 3] = [1.0, 0.52, 0.08];
/// The cycle panel's button in its part's frame: the screen and the button
/// together, `station:cycle-panel`'s element `panel`.
pub const BUTTON: [f32; 3] = [0.0, 0.1, 0.05];
/// How near the crosshair's ray must pass the button, metres.
pub const BUTTON_REACH: f32 = 0.2;
/// Where on a door's frame a hit works its panel, metres over the root's
/// deck: the bulkhead's panel is at 1.12 to 1.42, the hatch's at 1.1 to 1.32.
pub const HAND_HEIGHT: [f32; 2] = [1.0, 1.55];

/// A device of the station that the label and `E` treat apart from the
/// door rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StationThing {
    /// The cycle panel.
    Panel,
    /// One of the airlock's doors.
    AirlockDoor,
    /// The breaker.
    Breaker,
}

/// Which airlock door a joint id `"<instance>/<joint>"` is on, 0 inner and 1
/// outer.
#[must_use]
pub fn airlock_door(id: &str) -> Option<usize> {
    let instance = id.rsplit_once('/').map_or(id, |(instance, _)| instance);
    AIRLOCK_DOORS.iter().position(|door| *door == instance)
}

/// Whether a joint id is the breaker's lever.
#[must_use]
pub fn is_breaker(id: &str) -> bool {
    id.rsplit_once('/') == Some((BREAKER, BREAKER_JOINT))
}

/// What the console `id` reads: `console-{room}-{n}` by its room, with or
/// without a path in front. `None` for a console of a room with no text, or
/// for anything that is not a console.
#[must_use]
pub fn console_text(id: &str) -> Option<TextId> {
    let last = id.rsplit('/').next().unwrap_or(id);
    let rest = last.strip_prefix(CONSOLE)?;
    let room = rest
        .rsplit_once('-')
        .filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit()))
        .map_or(rest, |(room, _)| room);
    match room {
        "dock" => Some("dock-log"),
        "engineering" => Some("shift-log"),
        "hydro" => Some("hydro-schedule"),
        "bridge" => Some("orbital-note"),
        "galley" => Some("galley-menu"),
        _ => None,
    }
}

/// Whether `structure` is one of the station's.
#[must_use]
pub fn in_station(structure: &str) -> bool {
    structure.starts_with("station-")
}

/// A station door's name from its placement and joint: "Airlock door",
/// "Bulkhead" for a pair of leaves, "Hatch" for one, "Breaker".
#[must_use]
pub fn door_name(instance: &str, part: &str) -> Option<&'static str> {
    if AIRLOCK_DOORS.contains(&instance) {
        Some("Airlock door")
    } else if instance == BREAKER {
        Some("Breaker")
    } else if !instance.starts_with("door-") {
        None
    } else if part.starts_with("leaf-") {
        Some("Bulkhead")
    } else {
        Some("Hatch")
    }
}

/// What the station calls a thing the crosshair is on, for the label's
/// hint: the panel, an airlock door and the breaker.
#[must_use]
pub fn station_thing(thing: &Thing) -> Option<StationThing> {
    if !in_station(&thing.key.structure) {
        return None;
    }
    let instance = thing.key.instance.as_str();
    if is_airlock_panel(instance) {
        Some(StationThing::Panel)
    } else if AIRLOCK_DOORS.contains(&instance) {
        Some(StationThing::AirlockDoor)
    } else if instance == BREAKER {
        Some(StationThing::Breaker)
    } else {
        None
    }
}

/// The label's hint for a station device, and whether it is under `[E]`:
/// "Cycle" for the panel, "Cut the power" for the breaker, and a plain
/// "Cycled from the panel" for an airlock door.
#[must_use]
pub fn hint(thing: &Thing) -> Option<(&'static str, bool)> {
    match (station_thing(thing)?, thing.act) {
        (StationThing::Panel, _) => Some(("Cycle", true)),
        (StationThing::AirlockDoor, _) => Some(("Cycled from the panel", false)),
        (StationThing::Breaker, Some(Act::Open)) => Some(("Cut the power", true)),
        (StationThing::Breaker, Some(Act::Close)) => Some(("Restore the power", true)),
        (StationThing::Breaker, _) => None,
    }
}

/// The cycle panel of the placement `placement` as a thing. `E` on it does
/// nothing in [`target`](super::target); [`use_devices`] cycles.
#[must_use]
pub fn panel_thing(placement: &Placement) -> Thing {
    Thing {
        key: ThingKey {
            structure: placement.structure.clone(),
            instance: AIRLOCK_PANEL.to_owned(),
            part: "panel".to_owned(),
        },
        state: placement.state(AIRLOCK_PANEL),
        name: "Cycle panel".to_owned(),
        act: None,
        strike: false,
        empty: false,
    }
}

/// Where `t` along the line from the inner door's pivot (0) to the outer's
/// (1) the point `at` stands, on the ground plane.
#[must_use]
pub fn along(at: Vec3, inner: Vec3, outer: Vec3) -> f32 {
    let axis = (outer - inner).with_y(0.0);
    let length = axis.length_squared();
    if length < 1e-6 {
        return 0.0;
    }
    (at - inner).with_y(0.0).dot(axis) / length
}

/// The beacon's share of its light `elapsed` seconds into a cycle: full on
/// each whole second, dark half a second after.
#[must_use]
pub fn pulse(elapsed: f32) -> f32 {
    (0.5 + 0.5 * (TAU * PULSE_HZ * elapsed).cos()).powi(2)
}

/// The station's devices on one root, in the root's frame, read once from
/// its cooked placements.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct Devices {
    /// The cycle panels' buttons, one by each door.
    pub panels: Vec<Vec3>,
    /// The beacon's lens.
    pub beacon: Option<Vec3>,
    /// The vents: id and where each stands, facing its `+Z`.
    pub vents: Vec<(String, Transform)>,
}

impl Devices {
    /// The devices among `instances`.
    #[must_use]
    pub fn of(instances: &[CookedInstance]) -> Self {
        let mut devices = Self::default();
        for instance in instances {
            let id = instance.id.as_str();
            let pose = instance.pose;
            let at = |offset: [f32; 3]| {
                pose.transform_point(Vec3::from_array(offset).as_dvec3())
                    .as_vec3()
            };
            if is_airlock_panel(id) {
                devices.panels.push(at(BUTTON));
            } else if id == AIRLOCK_BEACON {
                devices.beacon = Some(at([0.0; 3]));
            } else if id.starts_with(AIRLOCK_VENT) {
                let place = Transform::from_translation(at([0.0; 3]))
                    .with_rotation(pose.rotation.as_quat());
                devices.vents.push((id.to_owned(), place));
            }
        }
        devices
    }
}

/// The airlock cycle under way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycle {
    /// The root whose airlock cycles.
    pub root: Entity,
    /// Seconds since it started.
    pub elapsed: f32,
    /// The door it opens when it is done, 0 inner and 1 outer.
    pub opens: usize,
}

/// Where the airlock stands. The ninth resource a save would keep.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Airlock {
    /// The cycle under way, if any.
    pub cycle: Option<Cycle>,
    /// Hold a cycle this far in, seconds, for a still: the cycle starts if
    /// none is under way and its clock stops there.
    pub hold: Option<f32>,
    /// Whether the doors have been set for where the player first stood.
    pub ready: bool,
}

/// The air event of a cycle: a vent of the airlock puffs.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct AirlockVent {
    /// The root it belongs to.
    pub root: Entity,
    /// The vent's placement id.
    pub vent: String,
    /// Where it stands, world metres.
    pub at: Vec3,
}

/// On the beacon's pulsing light, a child of the airlock's root.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AirlockBeacon;

/// On a vent's puff of steam, a child of the airlock's root.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AirlockPuff;

/// Whether the game walks the station; tests insert the [`Place`] too.
fn in_the_station(place: Option<Res<Place>>) -> bool {
    place.is_some_and(|place| *place == Place::Station)
}

/// Registers the airlock, the breaker, the panel's aim and the devices' `E`.
/// They run only in the station.
pub fn plugin(app: &mut App) {
    app.init_resource::<Airlock>()
        .init_resource::<StationPower>()
        .add_message::<AirlockVent>()
        .add_systems(
            Update,
            (
                read_devices.before(PlaySet::Aim),
                aim_panel.in_set(PlaySet::Aim).after(super::target::aim),
                use_devices.in_set(PlaySet::Act).before(super::target::act),
                open_locker.in_set(PlaySet::Act).after(super::target::act),
                (run_airlock, show_cycle).chain().in_set(PlaySet::Tick),
                follow_breaker.in_set(PlaySet::Tick),
            )
                .run_if(in_the_station),
        );
}

/// Read each root's devices once its cooked file is in, from its
/// [`RoomFurniture`] when it has one, as the lights read their fixtures.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn read_devices(
    mut commands: Commands,
    buildings: Option<Res<Assets<BakedBuildingAsset>>>,
    roots: Query<
        (Entity, Option<&AshlarBuilding>, Option<&RoomFurniture>),
        (
            Without<Devices>,
            Or<(With<AshlarBuilding>, With<RoomFurniture>)>,
        ),
    >,
) {
    for (root, building, furniture) in &roots {
        let devices = if let Some(furniture) = furniture {
            Devices::of(&furniture.0)
        } else if let Some(asset) =
            building.and_then(|building| buildings.as_ref()?.get(&building.building))
        {
            Devices::of(&asset.cooked().instances)
        } else {
            continue;
        };
        commands.entity(root).insert(devices);
    }
}

/// Put the cycle panel under the crosshair when its ray passes its button,
/// in reach and in front of what the ray met.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn aim_panel(
    collisions: Res<Collisions>,
    cameras: Query<&Transform, With<SliceCamera>>,
    players: Query<&Player>,
    roots: Query<(Entity, &GlobalTransform, &Devices)>,
    placements: Placements,
    mut target: ResMut<Target>,
) {
    if players.iter().any(|player| player.flying) {
        return;
    }
    let Some(eye) = cameras.iter().next() else {
        return;
    };
    let (from, ahead) = (eye.translation, *eye.forward());
    let hit = collisions.0.cast_ray(from, ahead, USE_REACH);
    let stop = hit.as_ref().map_or(USE_REACH, |hit| hit.distance) + 0.1;
    let nearer = target
        .0
        .as_ref()
        .map_or(f32::INFINITY, |aimed| aimed.distance);
    let mut best: Option<(f32, Entity, Vec3)> = None;
    for (root, at, devices) in &roots {
        for button in devices
            .panels
            .iter()
            .map(|local| at.transform_point(*local))
        {
            let along = (button - from).dot(ahead);
            let off = (button - from - ahead * along).length();
            let in_front =
                along > 0.0 && along <= USE_REACH && along <= stop && along < nearer + 0.1;
            if in_front && off <= BUTTON_REACH && best.is_none_or(|(d, ..)| along < d) {
                best = Some((along, root, button));
            }
        }
    }
    let Some((distance, root, point)) = best else {
        return;
    };
    let Some(placement) = placements.of(root) else {
        return;
    };
    target.set_if_neq(Target(Some(Aimed {
        thing: panel_thing(&placement),
        entity: root,
        distance,
        point,
    })));
}

/// `E` on the station's devices, read before the ordinary `E` so a panel
/// that `E` closes this frame is not then used: the cycle panel starts a
/// cycle, an airlock door refuses, and the bridge's card reader takes the
/// card.
#[allow(
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn use_devices(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    players: Query<&Player>,
    target: Res<Target>,
    panel: Res<Panel>,
    inventory: Res<Inventory>,
    mut locks: ResMut<Locks>,
    mut airlock: ResMut<Airlock>,
    mut say: MessageWriter<Say>,
) {
    let pressed = keys.is_some_and(|keys| keys.just_pressed(KeyCode::KeyE));
    let in_control = players
        .iter()
        .all(|player| player.controlled && !player.flying);
    let Some(aimed) = &target.0 else {
        return;
    };
    if !pressed || panel.0.is_some() || !in_control {
        return;
    }
    let thing = &aimed.thing;
    match station_thing(thing) {
        Some(StationThing::Panel) => {
            if airlock.cycle.is_some() {
                say.write(Say("The airlock is cycling.".to_owned()));
            } else {
                airlock.cycle = Some(Cycle {
                    root: aimed.entity,
                    elapsed: -1.0,
                    opens: usize::MAX,
                });
            }
            return;
        }
        Some(StationThing::AirlockDoor) => {
            say.write(Say("Use the cycle panel.".to_owned()));
            return;
        }
        _ => {}
    }
    let opens = matches!(thing.act, Some(Act::Open | Act::Close));
    if opens
        && lock(&thing.key) == Some(KEYCARD)
        && inventory.0.count(KEYCARD) > 0
        && locks.unlocked.insert(thing.state.clone())
    {
        say.write(Say(
            "The card reader takes the bridge card and blinks green.".to_owned(),
        ));
    }
}

/// Swing a locker's first door open as its search panel opens, and hand it
/// to [`OpenLid`] so it shuts when the panel closes.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn open_locker(
    target: Res<Target>,
    panel: Res<Panel>,
    mut lid: ResMut<OpenLid>,
    mut joints: Query<(Entity, &mut AshlarJoint, &ChildOf)>,
) {
    let (Some(aimed), Some(PanelKind::Container { state, .. })) = (&target.0, &panel.0) else {
        return;
    };
    if lid.0.is_some() || aimed.thing.key.part != LOCKER || *state != aimed.thing.state {
        return;
    }
    let root = joints
        .get(aimed.entity)
        .map_or(aimed.entity, |(_, _, parent)| parent.parent());
    let first = joints
        .iter_mut()
        .filter(|(_, joint, parent)| {
            parent.parent() == root
                && joint.kind.shuts()
                && joint
                    .id
                    .rsplit('/')
                    .next()
                    .is_some_and(|j| j.starts_with("door-"))
        })
        .min_by(|a, b| a.1.id.cmp(&b.1.id));
    if let Some((entity, mut joint, _)) = first {
        joint.open();
        lid.0 = Some(entity);
    }
}

/// One airlock's doors: each door's joints and the middle of their pivots.
#[derive(Clone, Debug, Default)]
struct Doors {
    joints: [Vec<Entity>; 2],
    pivots: [Vec3; 2],
}

/// Run the airlock: start a cycle the panel asked for or a still holds,
/// hold both doors shut while it runs, puff the vents, open the other door
/// when it is done, and between cycles never let both stand open.
#[allow(
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    clippy::too_many_lines,
    reason = "a Bevy system's parameters are its inputs; one cycle, start to end"
)]
pub fn run_airlock(
    time: Res<Time>,
    mut airlock: ResMut<Airlock>,
    mut joints: Query<(Entity, &mut AshlarJoint, &ChildOf, &GlobalTransform)>,
    players: Query<&Player>,
    roots: Query<(&GlobalTransform, Option<&Devices>)>,
    mut say: MessageWriter<Say>,
    mut vents: MessageWriter<AirlockVent>,
) {
    let mut found: BTreeMap<Entity, Doors> = BTreeMap::new();
    let mut counts: BTreeMap<(Entity, usize), f32> = BTreeMap::new();
    for (entity, joint, parent, at) in &joints {
        let Some(door) = airlock_door(&joint.id) else {
            continue;
        };
        let doors = found.entry(parent.parent()).or_default();
        doors.joints[door].push(entity);
        doors.pivots[door] += at.translation();
        *counts.entry((parent.parent(), door)).or_default() += 1.0;
    }
    for ((root, door), count) in counts {
        if let Some(doors) = found.get_mut(&root) {
            doors.pivots[door] /= count;
        }
    }
    let feet = players.iter().next().map(|player| player.walker.feet);
    let open = |joints: &Query<(Entity, &mut AshlarJoint, &ChildOf, &GlobalTransform)>,
                list: &[Entity]| {
        list.iter().any(|&entity| {
            joints
                .get(entity)
                .is_ok_and(|(_, joint, ..)| joint.target.abs() > 1e-6)
        })
    };
    let set = |joints: &mut Query<(Entity, &mut AshlarJoint, &ChildOf, &GlobalTransform)>,
               list: &[Entity],
               to_open: bool| {
        for &entity in list {
            if let Ok((_, mut joint, ..)) = joints.get_mut(entity) {
                if to_open {
                    joint.open();
                } else if joint.target.abs() > 0.0 {
                    joint.close();
                }
            }
        }
    };
    // A still asks for a cycle held part-way: start one on the first airlock.
    if airlock.hold.is_some()
        && airlock.cycle.is_none()
        && let Some(&root) = found.keys().next()
    {
        airlock.cycle = Some(Cycle {
            root,
            elapsed: -1.0,
            opens: usize::MAX,
        });
    }
    if let Some(mut cycle) = airlock.cycle {
        let Some(doors) = found.get(&cycle.root).cloned() else {
            airlock.cycle = None;
            return;
        };
        let side = feet.map_or(0.5, |at| along(at, doors.pivots[0], doors.pivots[1]));
        let starting = cycle.elapsed < 0.0;
        if starting {
            // The door that was open shuts; the other opens at the end. With
            // both shut, the one away from the player.
            cycle.opens = if open(&joints, &doors.joints[0]) {
                1
            } else if open(&joints, &doors.joints[1]) {
                0
            } else {
                usize::from(side <= 0.5)
            };
            cycle.elapsed = 0.0;
            say.write(Say(
                "The airlock seals. Air hisses from the vents.".to_owned()
            ));
        }
        set(&mut joints, &doors.joints[0], false);
        set(&mut joints, &doors.joints[1], false);
        let before = if starting { -1.0 } else { cycle.elapsed };
        cycle.elapsed = match airlock.hold {
            Some(held) => held.min(CYCLE - 1e-3),
            None if starting => 0.0,
            None => cycle.elapsed + time.delta_secs(),
        };
        if PUFFS
            .iter()
            .any(|&puff| before < puff && cycle.elapsed >= puff)
            && let Ok((at, Some(devices))) = roots.get(cycle.root)
        {
            for (vent, place) in &devices.vents {
                vents.write(AirlockVent {
                    root: cycle.root,
                    vent: vent.clone(),
                    at: at.transform_point(place.translation),
                });
            }
        }
        if cycle.elapsed >= CYCLE {
            // The other door, unless the player slipped out while it shut:
            // then their own side's, so nobody is shut out of the station.
            let opens = if side < 0.0 {
                0
            } else if side > 1.0 {
                1
            } else {
                cycle.opens
            };
            set(&mut joints, &doors.joints[opens], true);
            say.write(Say("The airlock opens.".to_owned()));
            airlock.cycle = None;
        } else {
            airlock.cycle = Some(cycle);
        }
        airlock.ready = true;
        return;
    }
    for doors in found.values() {
        let side = feet.map_or(0.0, |at| along(at, doors.pivots[0], doors.pivots[1]));
        let near = usize::from(side > 0.5);
        let both_shut = !open(&joints, &doors.joints[0]) && !open(&joints, &doors.joints[1]);
        if !airlock.ready && both_shut {
            // The airlock stands open to the side the player starts on.
            set(&mut joints, &doors.joints[near], true);
        } else if open(&joints, &doors.joints[0]) && open(&joints, &doors.joints[1]) {
            set(&mut joints, &doors.joints[1 - near], false);
        }
    }
    if !found.is_empty() {
        airlock.ready = true;
    }
}

/// While the airlock cycles, its beacon pulses and its vents puff steam;
/// when it is done they go.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn show_cycle(
    mut commands: Commands,
    airlock: Res<Airlock>,
    roots: Query<&Devices>,
    mut beacons: Query<(Entity, &mut PointLight), With<AirlockBeacon>>,
    puffs: Query<Entity, With<AirlockPuff>>,
) {
    let Some(cycle) = airlock.cycle.filter(|cycle| cycle.elapsed >= 0.0) else {
        for (entity, _) in &beacons {
            commands.entity(entity).despawn();
        }
        for entity in &puffs {
            commands.entity(entity).despawn();
        }
        return;
    };
    let intensity = BEACON_LUMENS * pulse(cycle.elapsed);
    if beacons.is_empty() {
        let Ok(devices) = roots.get(cycle.root) else {
            return;
        };
        let [r, g, b] = BEACON_AMBER;
        if let Some(at) = devices.beacon {
            commands.spawn((
                AirlockBeacon,
                PointLight {
                    intensity,
                    range: BEACON_RANGE,
                    color: Color::linear_rgb(r, g, b),
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_translation(at),
                ChildOf(cycle.root),
            ));
        }
        if puffs.is_empty() {
            for (k, (_, place)) in devices.vents.iter().enumerate() {
                commands.spawn((
                    AirlockPuff,
                    AshlarEmitter::new(steam(), 0xA1C0_0000 + u32::try_from(k).unwrap_or(0)),
                    *place,
                    ChildOf(cycle.root),
                ));
            }
        }
    } else {
        for (_, mut light) in &mut beacons {
            if (light.intensity - intensity).abs() > 1.0 {
                light.intensity = intensity;
            }
        }
    }
}

/// A vent's puff: white steam out of the nozzle's `+Z`, short-lived, rising
/// a little and spreading as it goes.
#[must_use]
pub fn steam() -> AshlarEffect {
    AshlarEffect {
        rate: 40.0,
        lifetime: [0.8, 1.5],
        prewarm: 0.0,
        shape: SpawnShape::Disc { radius: 0.05 },
        direction: Vec3::new(0.0, -0.3, 1.0).normalize(),
        spread: 0.35,
        speed: [0.8, 1.4],
        acceleration: Vec3::new(0.0, 0.4, 0.0),
        drag: 1.6,
        turbulence: [0.3, 0.6],
        size: [0.06, 0.5],
        size_jitter: 0.25,
        colour: [
            LinearRgba::new(0.85, 0.88, 0.9, 0.3),
            LinearRgba::new(0.85, 0.88, 0.9, 0.0),
        ],
        fade: [0.05, 0.5],
        sprite: ParticleSprite::Puff,
        blend: ParticleBlend::Alpha,
        light: ParticleLight {
            sun: 0.0,
            lamps: 1.0,
            ambient: LinearRgba::rgb(2.0, 2.0, 2.0),
        },
        soft: 0.3,
        bounds: 2.5,
        ..AshlarEffect::DEFAULT
    }
}

/// [`StationPower`] follows the breaker's lever: at zero the works and the
/// hab have power, thrown they have none. Said when it changes.
pub fn follow_breaker(
    joints: Query<&AshlarJoint>,
    mut power: ResMut<StationPower>,
    mut last: Local<Option<bool>>,
    mut say: MessageWriter<Say>,
) {
    let Some(on) = joints
        .iter()
        .find(|joint| is_breaker(&joint.id))
        .map(|joint| joint.target.abs() <= 1e-6)
    else {
        return;
    };
    if *last == Some(on) {
        return;
    }
    if last.is_some() {
        say.write(Say(if on {
            "The breaker closes. The strips come back up.".to_owned()
        } else {
            "The breaker drops. The works and the hab go to emergency light.".to_owned()
        }));
    }
    *last = Some(on);
    let wanted = StationPower { works: on, hab: on };
    if *power != wanted {
        *power = wanted;
    }
}
