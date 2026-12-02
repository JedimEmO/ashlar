//! The template game's walker over the cooked station, with no window and
//! no renderer: from the docking collar through the airlock, into every room
//! of every section and on to the bridge; every door stopping it shut and
//! letting it through open; and nothing it could jump onto standing too high.
//!
//! The collision world is built from the cooked files as `colliders.rs`
//! builds it in the game, every structure at its placement and every loose
//! thing at its own, through `CollisionWorld::add_cooked`. A door is an
//! instance `door-*` of a station structure; the test puts each one's joints
//! where it says, and every other joint at its `initial`.
//!
//! The landmark test needs no cook and runs with the rest of the suite: the
//! game's station numbers are the content's, and the spawn and every tour
//! shot stand in a room. The rest are `#[ignore]`d and meant for a release
//! build. They cook the station under `target/web-probe/station-walk/assets`,
//! with no maps and through the cache `slice-stats` shares, and `just
//! slice-check` runs them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "a test over cooked files, where a failure is the test failing, in renderer \
              coordinates and small counts, and a grid a few hundred cells a side"
)]
mod common;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

use ashlar::{CookedBuilding, Pose, furnish::FurnishRoom};
use bevy::math::{Vec2, Vec3};
use common::{affine, station, stem};
use integration_content::station::{self as content, Section, dock};
use integration_game::{
    landmarks::station as game,
    walk::{CollisionWorld, WalkInput, Walker, WalkerSettings},
};

/// A sixtieth of a second, as the game steps.
const DT: f32 = 1.0 / 60.0;

/// How far ahead the walker is steered: indoors, where a hatch is 1 m wide.
const LOOK_AHEAD: f32 = 0.8;

/// How the station's doors stand in a world: every one shut, or every one
/// open but for the airlock, whose two doors are never open together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Doors {
    Shut,
    /// The outer airlock door open and the inner shut: the collar's side.
    Outer,
    /// The inner airlock door open and the outer shut: the dock's side.
    Inner,
}

/// The airlock's two doors, as instances of the dock.
const OUTER: &str = "door-airlock-outer";
const INNER: &str = "door-airlock-inner";

/// Where a station structure's joint stands in a world of `doors`.
fn position(cooked: &CookedBuilding, index: usize, doors: Doors) -> f64 {
    let joint = &cooked.joints[index];
    let instance = cooked.instances[joint.instance as usize].id.as_str();
    let open = match (doors, instance) {
        (_, id) if !id.starts_with("door-") => return joint.initial,
        (Doors::Shut, _) | (Doors::Outer, INNER) | (Doors::Inner, OUTER) => false,
        _ => true,
    };
    if !open {
        return 0.0;
    }
    let [low, high] = joint.kind.limits().expect("a door that opens has limits");
    if high.abs() >= low.abs() { high } else { low }
}

/// Everything the walker collides with, the doors as `doors` says.
fn world(doors: Doors) -> CollisionWorld {
    let station = station();
    let settings = WalkerSettings::default();
    let mut world = CollisionWorld::new();
    let mut owner = 0;
    for chunk in &station.manifest.chunks {
        owner += 1;
        let hull = &station.files[&chunk.terrain_asset];
        world.add_cooked(
            owner,
            hull,
            affine(&Pose::at(chunk.terrain_translation), 1.0),
            |index| hull.joints[index].initial,
            settings.soft_sphere,
        );
        for placed in chunk.structures.iter().chain(&chunk.props) {
            owner += 1;
            let cooked = &station.files[&placed.asset];
            world.add_cooked(
                owner,
                cooked,
                affine(&placed.pose(), placed.scale),
                |index| position(cooked, index, doors),
                settings.soft_sphere,
            );
            for thing in &cooked.things {
                owner += 1;
                let file = &station.files[&thing.asset];
                world.add_cooked(
                    owner,
                    file,
                    affine(&placed.pose().compose(thing.pose), placed.scale),
                    |index| file.joints[index].initial,
                    settings.soft_sphere,
                );
            }
        }
    }
    world
}

/// One world for each way the doors stand, built once.
fn worlds() -> &'static BTreeMap<Doors, CollisionWorld> {
    static WORLDS: OnceLock<BTreeMap<Doors, CollisionWorld>> = OnceLock::new();
    WORLDS.get_or_init(|| {
        [Doors::Shut, Doors::Outer, Doors::Inner]
            .into_iter()
            .map(|doors| (doors, world(doors)))
            .collect()
    })
}

/// The station's sections as the content step builds them, for their rooms.
fn sections() -> &'static [Section] {
    static SECTIONS: OnceLock<Vec<Section>> = OnceLock::new();
    SECTIONS.get_or_init(|| content::sections().expect("the station builds"))
}

fn flat(at: [f64; 2]) -> Vec2 {
    Vec2::new(at[0] as f32, at[1] as f32)
}

/// Whether `p` is inside the ring, by the even-odd rule.
fn in_ring(ring: &[[f64; 2]], p: Vec2) -> bool {
    let mut inside = false;
    for (k, a) in ring.iter().enumerate() {
        let b = ring[(k + 1) % ring.len()];
        let (a, b) = (flat(*a), flat(b));
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

/// The section and room whose ring `p` stands in.
fn room_at(p: Vec2) -> Option<(&'static str, &'static FurnishRoom)> {
    sections().iter().find_map(|section| {
        section
            .rooms
            .iter()
            .find(|room| in_ring(&room.ring, p))
            .map(|room| (section.id, room))
    })
}

/// The yaw that faces a walker at `from` towards `to`: zero looks along −Z.
fn yaw_towards(from: Vec2, to: Vec2) -> f32 {
    let d = to - from;
    (-d.x).atan2(-d.y)
}

// --------------------------------------------------------------- landmarks

#[test]
fn the_game_and_the_content_agree_on_the_station() {
    let close = |game: f32, content: f64, name: &str| {
        assert!(
            (f64::from(game) - content).abs() <= 1e-3,
            "{name}: the game has {game}, the content {content}"
        );
    };
    close(game::DECK, content::DECK, "DECK");
    close(game::BAY, content::BAY, "BAY");
    close(game::SPAWN[0], content::SPAWN[0], "SPAWN");
    close(game::SPAWN[1], content::SPAWN[1], "SPAWN");
    // The spawn faces the way the content says, which is the walk's first leg.
    let facing = Vec2::new(-game::SPAWN_YAW.sin(), -game::SPAWN_YAW.cos());
    let wanted = flat(content::SPAWN_FACING).normalize();
    let leg = (flat(content::WALK[1]) - flat(content::WALK[0])).normalize();
    assert!(
        facing.dot(wanted) > 0.999 && wanted.dot(leg) > 0.999,
        "SPAWN_YAW faces {facing}, the content {wanted}, the walk leaves along {leg}"
    );
    assert_eq!(
        content::WALK[0],
        content::SPAWN,
        "the walk starts at the spawn"
    );

    // The spawn stands in the collar, and the walk ends on the bridge.
    let (section, room) = room_at(game::SPAWN.into()).expect("the spawn stands in a room");
    assert_eq!((section, room.id.as_str()), (dock::ID, "collar"));
    let end = room_at(flat(content::WALK[1])).expect("the walk ends in a room");
    assert_eq!(end.0, content::bridge::ID, "the walk ends in {}", end.1.id);

    // The stills' cycle panel, dock console and the ghost's bulkhead stand
    // where the content placed them.
    let section = |id: &str| {
        sections()
            .iter()
            .find(|section| section.id == id)
            .unwrap_or_else(|| panic!("{id} is built"))
    };
    let placed = |id: &str, instance: &str| {
        let instance = section(id)
            .building
            .recipe()
            .instances
            .iter()
            .find(|each| each.id == instance)
            .unwrap_or_else(|| panic!("{id} has no {instance}"));
        instance.pose.transform_point(ashlar::glam::DVec3::ZERO)
    };
    let panel = placed(dock::ID, "airlock-panel");
    let [x, y, z] = integration_game::play::stills::AIRLOCK_PANEL;
    close(x, panel.x, "AIRLOCK_PANEL");
    // The button stands on the panel's face, a few centimetres off the wall
    // and a little over the panel's origin.
    assert!(
        (f64::from(y) - panel.y).abs() <= 0.3 && (f64::from(z) - panel.z).abs() <= 0.1,
        "AIRLOCK_PANEL: the button at {y}, {z}, the panel at {}, {}",
        panel.y,
        panel.z
    );
    let console = section(dock::ID)
        .placements
        .iter()
        .find(|p| p.id.as_str() == "console-dock-1")
        .expect("the dock has its console")
        .pose
        .transform_point(ashlar::glam::DVec3::ZERO);
    let [x, z] = integration_game::play::stills::DOCK_CONSOLE;
    close(x, console.x, "DOCK_CONSOLE");
    // The console is placed by its back on the wall; the still aims at its
    // middle, less than half a metre out.
    assert!(
        (0.0..=0.5).contains(&(console.z - f64::from(z))),
        "DOCK_CONSOLE: the still's middle at z {z}, the console's back at {}",
        console.z
    );
    let bulkhead = placed(content::hab::ID, "door-bulkhead-east");
    let [x, z] = integration_game::capture::HAB_BULKHEAD;
    close(x, bulkhead.x, "HAB_BULKHEAD");
    close(z, bulkhead.z, "HAB_BULKHEAD");

    // Every tour shot's feet stand in a room of a built section, or under
    // the arboretum's dome, which is no planned room;
    // `every_still_under_the_dome_stands_clear_of_the_drum` holds those.
    let lost: Vec<&str> = game::SHOTS
        .iter()
        .chain(&game::CREW_SHOTS)
        .filter(|shot| room_at(shot.1.into()).is_none() && !under_the_dome(shot.1))
        .map(|shot| shot.0)
        .collect();
    assert_eq!(lost, Vec::<&str>::new(), "shots standing in no room");
}

/// Whether world `[x, z]` is inside the arboretum's drum.
fn under_the_dome(feet: [f32; 2]) -> bool {
    use integration_content::station::arboretum;
    f64::from(Vec2::from(feet).distance(flat(arboretum::CENTRE))) <= arboretum::R_IN
}

/// A still under the dome stands where the walker could: its feet at least
/// the walker's radius in from the drum's inner face.
#[test]
fn every_still_under_the_dome_stands_clear_of_the_drum() {
    use integration_content::station::arboretum;
    let radius = f64::from(WalkerSettings::default().radius);
    let axis = flat(arboretum::CENTRE);
    let mut under = 0;
    for (name, feet, ..) in game::SHOTS.iter().chain(&game::CREW_SHOTS) {
        if !under_the_dome(*feet) {
            continue;
        }
        under += 1;
        let from_axis = f64::from(Vec2::from(*feet).distance(axis));
        assert!(
            from_axis <= arboretum::R_IN - radius,
            "{name}: the feet {from_axis:.2} m from the dome's axis, the drum's face at {} m",
            arboretum::R_IN
        );
    }
    assert!(under >= 3, "only {under} stills under the dome");
}

/// Whatever one of the crew does, it is in the station's table, and the last clip the
/// game would put them in is one every one of them is cooked with.
#[test]
fn whatever_the_crew_do_falls_back_on_a_clip_they_all_have() {
    use ashlar_people_life::Voice;
    use integration_content::station::village;
    let village = village::village(sections(), |_| [1.2, 2.6], |_| 0).expect("the crew's village");
    let settings = integration_game::people::settings();
    let mut doings: Vec<(&str, &ashlar_people_life::ActivityId)> = Vec::new();
    for resident in &village.residents {
        doings.extend(
            resident
                .routine
                .tasks
                .iter()
                .map(|task| (resident.name.as_str(), &task.doing)),
        );
    }
    for place in &village.places {
        doings.extend(
            place
                .spots
                .iter()
                .flat_map(|spot| spot.doing.iter().map(|doing| (place.name.as_str(), doing))),
        );
    }
    for (who, doing) in doings {
        if doing.is(ashlar_people_life::ActivityId::SLEEP) {
            continue;
        }
        assert!(
            village.activities.get(doing).is_some(),
            "{who} names `{doing}`, which the station's table does not define"
        );
        for voice in [Voice::Alone, Voice::Speaking, Voice::Listening] {
            let clips = settings.clips_for(&village.activities, doing, voice);
            let last = clips.last().expect("never empty").as_str();
            assert!(
                integration_content::people::STANDING.contains(&last),
                "{who}: `{doing}` falls back on `{last}`, which nobody is cooked with"
            );
        }
    }
}

#[test]
fn every_still_from_outside_stands_clear_of_the_station() {
    // Every still from outside has its feet in a room and its camera well
    // clear of every room and its walls, where the game takes it for outside:
    // its exposure, no haze and the floodlights.
    let clear = integration_game::lights::STATION_INDOORS + 0.5;
    let near: Vec<String> = game::OUTSIDE_SHOTS
        .iter()
        .filter_map(|(name, eye, _, _)| {
            let eye = Vec2::new(eye[0], eye[2]);
            let gap = rooms()
                .iter()
                .map(|(_, room)| {
                    let (lo, hi) = room.ring.iter().fold(
                        (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
                        |(lo, hi), [x, z]| {
                            #[expect(clippy::cast_possible_truncation, reason = "metres")]
                            let q = Vec2::new(*x as f32, *z as f32);
                            (lo.min(q), hi.max(q))
                        },
                    );
                    (lo - eye).max(eye - hi).max(Vec2::ZERO).length()
                })
                .fold(f32::INFINITY, f32::min);
            (gap < clear).then(|| format!("{name} is {gap:.2} m from a room"))
        })
        .collect();
    assert_eq!(near, Vec::<String>::new(), "outside stills too near a room");
    assert!(
        room_at(game::SPAWN.into()).is_some(),
        "the outside stills' feet"
    );
}

// -------------------------------------------------------------- the route

/// A doorway between two rooms: each side's middle on its room line and
/// its unit normal into its room.
#[derive(Clone, Debug)]
struct Doorway {
    rooms: [usize; 2],
    at: [Vec2; 2],
    inward: [Vec2; 2],
}

impl Doorway {
    /// The point `metres` into side `side`'s room from its middle.
    fn into(&self, side: usize, metres: f32) -> Vec2 {
        self.at[side] + self.inward[side] * metres
    }

    fn middle(&self) -> Vec2 {
        self.at[0].midpoint(self.at[1])
    }
}

/// Every room of every section, `section/room`, with its ring.
fn rooms() -> Vec<(String, &'static FurnishRoom)> {
    sections()
        .iter()
        .flat_map(|section| {
            section
                .rooms
                .iter()
                .map(move |room| (format!("{}/{}", section.id, room.id), room))
        })
        .collect()
}

/// Every doorway: a door of one room facing a door of another within a
/// junction's collar, square across from it.
fn doorways(rooms: &[(String, &FurnishRoom)]) -> Vec<Doorway> {
    let doors: Vec<(usize, Vec2, Vec2)> = rooms
        .iter()
        .enumerate()
        .flat_map(|(k, (_, room))| {
            room.openings
                .iter()
                .filter(|opening| opening.door)
                .map(move |opening| (k, flat(opening.at), flat(opening.inward).normalize()))
        })
        .collect();
    let mut out = Vec::new();
    for (i, &(a, at_a, in_a)) in doors.iter().enumerate() {
        for &(b, at_b, in_b) in &doors[i + 1..] {
            let gap = at_b - at_a;
            if a != b
                && gap.length() <= 0.8
                && in_a.dot(in_b) < -0.9
                && gap.perp_dot(in_a).abs() < 0.2
            {
                out.push(Doorway {
                    rooms: [a, b],
                    at: [at_a, at_b],
                    inward: [in_a, in_b],
                });
            }
        }
    }
    out
}

/// One leg of the route: where it goes, and the doorway it crosses.
struct Leg {
    to: Vec2,
    crosses: Option<Vec2>,
}

/// The middle of a room's ring, for which way along the spine it lies.
fn centre(room: &FurnishRoom) -> Vec2 {
    room.ring.iter().map(|&p| flat(p)).sum::<Vec2>() / room.ring.len() as f32
}

/// The route from the collar into every room and on to the bridge: depth
/// first through every doorway, each crossed by points 0.55 m either side of
/// it and each room's approach points 0.9 m in from each of its doors. At
/// each room the doorway on towards the bridge is taken last and not walked
/// back, so the route ends there.
fn route(rooms: &[(String, &FurnishRoom)], doorways: &[Doorway], start: usize) -> Vec<Leg> {
    struct Walk<'a> {
        rooms: &'a [(String, &'a FurnishRoom)],
        doorways: &'a [Doorway],
        seen: BTreeSet<usize>,
        legs: Vec<Leg>,
    }
    impl Walk<'_> {
        fn go(&mut self, to: Vec2) {
            self.legs.push(Leg { to, crosses: None });
        }

        fn cross(&mut self, door: &Doorway, from: usize) {
            self.go(door.into(from, 0.9));
            self.go(door.into(from, 0.55));
            self.legs.push(Leg {
                to: door.into(1 - from, 0.55),
                crosses: Some(door.middle()),
            });
            self.go(door.into(1 - from, 0.9));
        }

        fn visit(&mut self, room: usize) {
            self.seen.insert(room);
            let mut here: Vec<(Doorway, usize)> = self
                .doorways
                .iter()
                .filter_map(|door| {
                    let side = door.rooms.iter().position(|&r| r == room)?;
                    Some((door.clone(), side))
                })
                .collect();
            // The room's approach points, before any doorway out of it.
            for (door, side) in &here {
                self.go(door.into(*side, 0.9));
            }
            let east =
                |(door, side): &(Doorway, usize)| centre(self.rooms[door.rooms[1 - side]].1).x;
            here.sort_by(|a, b| east(a).total_cmp(&east(b)));
            let onward = here
                .iter()
                .rposition(|(door, side)| {
                    let next = door.rooms[1 - side];
                    !self.seen.contains(&next)
                        && centre(self.rooms[next].1).x > centre(self.rooms[room].1).x + 1.0
                })
                .map(|at| here.remove(at));
            for (door, side) in here.iter().chain(&onward) {
                let next = door.rooms[1 - side];
                if self.seen.contains(&next) {
                    continue;
                }
                self.cross(door, *side);
                self.visit(next);
                let last = onward.as_ref().is_some_and(|(o, _)| o.rooms == door.rooms);
                if !last {
                    self.cross(door, 1 - side);
                }
            }
        }
    }
    let mut walk = Walk {
        rooms,
        doorways,
        seen: BTreeSet::new(),
        legs: Vec::new(),
    };
    walk.visit(start);
    walk.legs
}

/// Step `walker` towards `end` in a straight line at a walk, steered at the
/// point 0.8 m ahead, until it is within 0.25 m or `seconds` pass, calling
/// `each` after every step. Answers the steps taken.
fn walk_to(
    world: &CollisionWorld,
    walker: &mut Walker,
    end: Vec2,
    seconds: f32,
    mut each: impl FnMut(&Walker),
) -> usize {
    let settings = WalkerSettings::default();
    let start = Vec2::new(walker.feet.x, walker.feet.z);
    let steps = (seconds / DT).ceil() as usize;
    for step in 0..steps {
        let at = Vec2::new(walker.feet.x, walker.feet.z);
        if at.distance(end) < 0.25 {
            return step;
        }
        // The point 0.8 m on along the leg from the walker's nearest point.
        let leg = end - start;
        let t = if leg.length_squared() > 0.0 {
            ((at - start).dot(leg) / leg.length_squared()).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let ahead = (t + LOOK_AHEAD / leg.length().max(1e-3)).min(1.0);
        walker.yaw = yaw_towards(at, start + leg * ahead);
        let input = WalkInput {
            forward: 1.0,
            right: 0.0,
            run: false,
        };
        walker.step(world, input, DT, &settings);
        each(walker);
    }
    steps
}

/// A walker standing on the deck at `at`, settled, facing `towards`.
fn stand(world: &CollisionWorld, at: Vec2, towards: Vec2) -> Walker {
    let settings = WalkerSettings::default();
    let mut walker = Walker::new(
        Vec3::new(at.x, game::DECK + 0.05, at.y),
        yaw_towards(at, towards),
    );
    for _ in 0..30 {
        walker.step(world, WalkInput::default(), DT, &settings);
    }
    walker
}

/// The cooked room, `structure/room`, `feet` stand in.
fn cooked_room(feet: Vec3) -> Option<String> {
    let station = station();
    let point = (feet + Vec3::Y * 0.3).as_dvec3();
    station.manifest.chunks.iter().find_map(|chunk| {
        chunk.structures.iter().find_map(|placed| {
            let local = placed.pose().inverse().transform_point(point);
            station.files[&placed.asset]
                .rooms
                .iter()
                .find(|room| room.contains(local))
                .map(|room| format!("{}/{}", stem(&placed.asset), room.id))
        })
    })
}

/// The middle of the dock's door `id` on its room line, world `[x, z]`.
fn dock_door(id: &str) -> Vec2 {
    let (_, at, _, _) = dock::DOORS
        .iter()
        .find(|door| door.0 == id)
        .unwrap_or_else(|| panic!("the dock has no door {id}"));
    flat(*at)
}

#[test]
#[ignore = "cooks the station; run in release with `just slice-check`"]
fn the_walker_goes_from_the_collar_through_every_room_to_the_bridge() {
    let worlds = worlds();
    let settings = WalkerSettings::default();
    let rooms = rooms();
    let doorways = doorways(&rooms);
    let start = rooms
        .iter()
        .position(|(key, _)| key == &format!("{}/collar", dock::ID))
        .expect("the dock has a collar");
    let legs = route(&rooms, &doorways, start);
    let [outer, inner] = [dock_door("airlock-outer"), dock_door("airlock-inner")];
    let spawn = Vec2::from(game::SPAWN);
    // The walk begins as the game does, the airlock open to the collar.
    let mut doors = Doors::Outer;
    let mut walker = stand(&worlds[&doors], spawn, legs[0].to);
    let mut stood: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let (mut steps, mut grounded) = (0usize, 0usize);
    let (mut previous, mut worst_drop, mut dropped_at) = (None::<(Vec3, bool)>, 0.0f32, Vec3::ZERO);
    let mut stuck = None;
    for (index, leg) in legs.iter().enumerate() {
        // The airlock cycles before a crossing of one of its doors, so the
        // other is shut on every frame of the crossing.
        if let Some(middle) = leg.crosses {
            if middle.distance(outer) < 0.8 {
                doors = Doors::Outer;
            } else if middle.distance(inner) < 0.8 {
                doors = Doors::Inner;
            }
        }
        let world = &worlds[&doors];
        walk_to(world, &mut walker, leg.to, 15.0, |walker| {
            steps += 1;
            grounded += usize::from(walker.grounded);
            if let Some((feet, true)) = previous {
                let drop = feet.y - walker.feet.y;
                if drop > worst_drop {
                    worst_drop = drop;
                    dropped_at = walker.feet;
                }
            }
            previous = Some((walker.feet, walker.grounded));
            let here = cooked_room(walker.feet);
            for (id, (run, best)) in &mut stood {
                if here.as_deref() == Some(id.as_str()) {
                    *run += 1;
                    *best = (*best).max(*run);
                } else {
                    *run = 0;
                }
            }
            if let Some(here) = here {
                stood.entry(here).or_insert((1, 1));
            }
        });
        let at = Vec2::new(walker.feet.x, walker.feet.z);
        if at.distance(leg.to) >= 0.25 {
            stuck = Some(format!(
                "leg {index} of {} to {} ended at {} in {:?}",
                legs.len(),
                leg.to,
                walker.feet,
                cooked_room(walker.feet)
            ));
            break;
        }
    }
    let wanted: BTreeSet<String> = rooms.iter().map(|(key, _)| key.clone()).collect();
    let entered: BTreeSet<String> = stood
        .iter()
        .filter(|(_, (_, best))| *best >= 10)
        .map(|(id, _)| id.clone())
        .collect();
    let missed: Vec<&String> = wanted.difference(&entered).collect();
    let share = grounded as f32 / steps.max(1) as f32;
    eprintln!(
        "{} legs over {} doorways in {:.1} s; grounded {:.1} %; worst drop {worst_drop:.3} m to \
         {dropped_at}; ended at {} in {:?}; rooms {:?}",
        legs.len(),
        doorways.len(),
        steps as f32 * DT,
        share * 100.0,
        walker.feet,
        cooked_room(walker.feet),
        stood
            .iter()
            .map(|(id, (_, best))| (id.as_str(), *best))
            .collect::<Vec<_>>()
    );
    assert_eq!(stuck, None, "the walker was stopped");
    assert_eq!(missed, Vec::<&String>::new(), "rooms never stood in");
    assert!(share >= 0.95, "grounded on {:.1} % of steps", share * 100.0);
    assert!(
        worst_drop <= settings.snap + 0.02,
        "the feet dropped {worst_drop:.3} m in one step from the ground, to {dropped_at}"
    );
    let end = cooked_room(walker.feet).unwrap_or_default();
    assert!(
        end.starts_with(content::bridge::ID),
        "the route ends in {end}, not on the bridge"
    );
}

/// Every doorway a door shuts, with the door instance nearest its middle.
fn doors_of(doorways: &[Doorway]) -> Vec<(Doorway, String)> {
    let station = station();
    let mut pivots: Vec<(String, Vec2)> = Vec::new();
    for placed in station.manifest.chunks.iter().flat_map(|c| &c.structures) {
        let cooked = &station.files[&placed.asset];
        for (index, joint) in cooked.joints.iter().enumerate() {
            let instance = &cooked.instances[joint.instance as usize].id;
            if instance.starts_with("door-") {
                let at = placed
                    .pose()
                    .transform_point(cooked.joint_pose(index, 0.0).translation);
                pivots.push((
                    format!("{}/{instance}", stem(&placed.asset)),
                    Vec2::new(at.x as f32, at.z as f32),
                ));
            }
        }
    }
    doorways
        .iter()
        .filter_map(|door| {
            let middle = door.middle();
            let (name, at) = pivots
                .iter()
                .min_by(|a, b| a.1.distance(middle).total_cmp(&b.1.distance(middle)))?;
            (at.distance(middle) <= 1.3).then(|| (door.clone(), name.clone()))
        })
        .collect()
}

#[test]
#[ignore = "cooks the station; run in release with `just slice-check`"]
fn every_station_door_stops_the_walker_shut_and_lets_it_through_open() {
    let worlds = worlds();
    let rooms = rooms();
    let doorways = doorways(&rooms);
    let doors = doors_of(&doorways);
    // Three in the dock, the hab's five hatches and its east bulkhead, and
    // the works' two side bulkheads and its east one; the mess's arch has no
    // leaf.
    assert!(
        doors.len() >= 12,
        "only {} of {} doorways have a door",
        doors.len(),
        doorways.len()
    );
    let mut failures = Vec::new();
    for (door, name) in &doors {
        // The airlock's doors open only with the other shut.
        let open = if name.ends_with(INNER) {
            Doors::Inner
        } else {
            Doors::Outer
        };
        for side in 0..2 {
            let (from, to) = (door.into(side, 1.0), door.into(1 - side, 1.5));
            // How far past the far side's room line the feet got.
            let past = |walker: &Walker| {
                (Vec2::new(walker.feet.x, walker.feet.z) - door.at[1 - side])
                    .dot(door.inward[1 - side])
            };
            let mut shut = stand(&worlds[&Doors::Shut], from, to);
            walk_to(&worlds[&Doors::Shut], &mut shut, to, 5.0, |_| {});
            let mut through = stand(&worlds[&open], from, to);
            walk_to(&worlds[&open], &mut through, to, 5.0, |_| {});
            eprintln!(
                "{name} from {} towards {}: shut {:.2} m past, open {:.2} m past",
                rooms[door.rooms[side]].0,
                rooms[door.rooms[1 - side]].0,
                past(&shut),
                past(&through)
            );
            if past(&shut) > 0.0 {
                failures.push(format!(
                    "{name}: shut, the walker got {:.2} m into {}",
                    past(&shut),
                    rooms[door.rooms[1 - side]].0
                ));
            }
            if past(&through) < 1.0 {
                failures.push(format!(
                    "{name}: open, the walker stopped {:.2} m into {}, at {}",
                    past(&through),
                    rooms[door.rooms[1 - side]].0,
                    through.feet
                ));
            }
        }
    }
    // The interlock: from inside the airlock, the door the airlock holds
    // shut stops the walker, on either side.
    let airlock = dock_door("airlock-outer").midpoint(dock_door("airlock-inner"));
    for (doors, towards) in [
        (Doors::Outer, dock_door("airlock-inner") + Vec2::X * 1.5),
        (Doors::Inner, dock_door("airlock-outer") - Vec2::X * 1.5),
    ] {
        let mut walker = stand(&worlds[&doors], airlock, towards);
        walk_to(&worlds[&doors], &mut walker, towards, 5.0, |_| {});
        let room = cooked_room(walker.feet).unwrap_or_default();
        if room != format!("{}/airlock", dock::ID) {
            failures.push(format!(
                "with the airlock {doors:?}, the walker left it for {room} at {}",
                walker.feet
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

// ---------------------------------------------------------------- the jump

/// The grid the station's floor is sampled on, metres.
const SAMPLE: f32 = 0.25;

/// How far round a top a walker may stand to jump onto it, metres.
const AROUND: f32 = 1.0;

/// The highest a walker may get onto, metres over the deck: a head on a top
/// any higher is in a ceiling's void or the trays under it.
const HIGHEST: f32 = 1.25;

/// A surface a walker could stand on: where, and what it is.
#[derive(Clone, Debug)]
struct Top {
    point: Vec3,
    what: String,
}

/// Every surface a walker could stand on in the column at `(x, z)`, from the
/// highest ceiling down to the deck: one it is not inside, no steeper than
/// its steepest ground, with its height clear above it.
fn tops_at(
    world: &CollisionWorld,
    x: f32,
    z: f32,
    settings: &WalkerSettings,
    names: &BTreeMap<u64, String>,
) -> Vec<Top> {
    let mut out = Vec::new();
    let mut from = Vec3::new(x, 4.5, z);
    while from.y > game::DECK - 0.2 {
        let Some(hit) = world.cast_ray(from, Vec3::NEG_Y, from.y - game::DECK + 0.3) else {
            break;
        };
        if hit.distance <= 0.01 {
            // Inside something: go on below it.
            from.y -= 0.05;
            continue;
        }
        let above = hit.point + Vec3::Y * 0.05;
        let clear = world.cast_ray(above, Vec3::Y, settings.height).is_none();
        if clear && hit.normal.y >= settings.max_slope.cos() {
            let what = match (&hit.element, names.get(&hit.owner)) {
                (Some((instance, element)), Some(name)) => format!("{name}/{instance}/{element}"),
                (None, Some(name)) => name.clone(),
                _ => format!("{:?}", hit.kind),
            };
            out.push(Top {
                point: hit.point,
                what,
            });
        }
        from.y = hit.point.y - 0.02;
    }
    out
}

/// Whether a walker on `from` could jump onto `to`: no higher than its
/// reach over it, nothing over its head on the way up, and nothing between
/// at the height it lands at.
fn jumps(world: &CollisionWorld, from: &Top, to: &Top, settings: &WalkerSettings) -> bool {
    let rise = to.point.y - from.point.y;
    if rise > settings.jump_height + settings.step_height {
        return false;
    }
    let start = from.point + Vec3::Y * 0.05;
    let up = (to.point.y - from.point.y).max(0.0) + settings.height;
    if world.cast_ray(start, Vec3::Y, up).is_some() {
        return false;
    }
    let level = Vec3::new(from.point.x, to.point.y + 0.1, from.point.z);
    let across = Vec3::new(to.point.x, to.point.y + 0.1, to.point.z) - level;
    across.length() < 1e-3
        || world
            .cast_ray(level, across.normalize(), across.length())
            .is_none()
}

#[test]
#[ignore = "cooks the station; run in release with `just slice-check`"]
fn station_jump() {
    let settings = WalkerSettings::default();
    let station = station();
    // The station as it stands in the game: the airlock open to the dock,
    // every other door open, so the junction collars count too.
    let world = &worlds()[&Doors::Inner];
    let mut names = BTreeMap::new();
    let mut owner = 0u64;
    for chunk in &station.manifest.chunks {
        owner += 1;
        names.insert(owner, stem(&chunk.terrain_asset).to_owned());
        for placed in &chunk.structures {
            owner += 1;
            names.insert(owner, stem(&placed.asset).to_owned());
            for thing in &station.files[&placed.asset].things {
                owner += 1;
                names.insert(owner, stem(&thing.asset).to_owned());
            }
        }
    }
    // Every room's ring, a metre round.
    let (mut min, mut max) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
    for (_, room) in rooms() {
        for &p in &room.ring {
            min = min.min(flat(p));
            max = max.max(flat(p));
        }
    }
    let (min, max) = (min - Vec2::splat(AROUND), max + Vec2::splat(AROUND));
    let cells = ((max - min) / SAMPLE).ceil();
    let (cols, rows) = (cells.x as usize + 1, cells.y as usize + 1);
    let mut grid: Vec<Vec<Top>> = Vec::with_capacity(cols * rows);
    for row in 0..rows {
        for col in 0..cols {
            let at = min + Vec2::new(col as f32, row as f32) * SAMPLE;
            grid.push(tops_at(world, at.x, at.y, &settings, &names));
        }
    }
    // Out from the deck: a top a step over it is walked onto, and from there
    // a top is reached by a jump from any reached top within a metre.
    let mut reached: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut pending = Vec::new();
    for (cell, tops) in grid.iter().enumerate() {
        for (k, top) in tops.iter().enumerate() {
            if top.point.y <= game::DECK + settings.step_height {
                reached.insert((cell, k));
                pending.push((cell, k));
            }
        }
    }
    let span = (AROUND / SAMPLE).round() as isize;
    while let Some((cell, k)) = pending.pop() {
        let (col, row) = ((cell % cols) as isize, (cell / cols) as isize);
        let from = grid[cell][k].clone();
        for dr in -span..=span {
            for dc in -span..=span {
                let (c, r) = (col + dc, row + dr);
                if c < 0 || r < 0 || c >= cols as isize || r >= rows as isize {
                    continue;
                }
                let next = r as usize * cols + c as usize;
                for (j, to) in grid[next].iter().enumerate() {
                    if to.point.y > from.point.y + 0.05
                        && !reached.contains(&(next, j))
                        && jumps(world, &from, to, &settings)
                    {
                        reached.insert((next, j));
                        pending.push((next, j));
                    }
                }
            }
        }
    }
    let mut high = Vec::new();
    let mut highest = f32::NEG_INFINITY;
    for &(cell, k) in &reached {
        let top = &grid[cell][k];
        let height = top.point.y - game::DECK;
        let raised = height > settings.step_height;
        if raised {
            highest = highest.max(height);
        }
        let outside = raised && cooked_room(top.point).is_none();
        if height > HIGHEST || outside {
            high.push(format!(
                "{} at {} ({height:.2} m{})",
                top.what,
                top.point,
                if outside { ", in no room" } else { "" }
            ));
        }
    }
    high.sort();
    high.dedup_by(|a, b| a.split(" at ").next() == b.split(" at ").next());
    eprintln!(
        "{} tops reached of {} over {cols} by {rows} columns; the highest raised one {highest:.2} m",
        reached.len(),
        grid.iter().map(Vec::len).sum::<usize>()
    );
    assert!(
        high.is_empty(),
        "tops a walker gets onto above {HIGHEST} m or out of every room:\n{}",
        high.join("\n")
    );
}

// -------------------------------------------------------------- the crew

/// A person's half width at the hips and shoulders, metres: how far either side of the
/// line they walk a wall or a fitting has to be.
const HALF_WIDTH: f32 = 0.2;

/// Whether a person walking from `a` to `b` meets anything that stands still: rays along
/// the line at the shin, the hip and the chest, down its middle and at either side.
fn blocked(world: &CollisionWorld, a: Vec2, b: Vec2) -> Option<(f32, f32)> {
    let along = b - a;
    let length = along.length();
    if length < 1e-3 {
        return None;
    }
    let side = Vec2::new(-along.y, along.x) / length;
    for height in [0.25, 0.9, 1.45] {
        for offset in [-HALF_WIDTH, 0.0, HALF_WIDTH] {
            let from = a + side * offset;
            let start = Vec3::new(from.x, height, from.y);
            let direction = Vec3::new(along.x, 0.0, along.y) / length;
            if let Some(hit) = world.cast_ray(start, direction, length) {
                return Some((height, hit.distance));
            }
        }
    }
    None
}

#[test]
#[ignore = "cooks the station; run in release with `just slice-check`"]
fn the_crew_walk_no_way_through_a_wall_or_a_fitting() {
    use integration_content::station::village;
    let village = village::village(sections(), |_| [1.2, 2.6], |_| 0).expect("the crew's village");
    // Every door open but the airlock's inner one: nobody of the crew goes through it.
    let world = &worlds()[&Doors::Outer];
    let node = |n: u16| Vec2::from(village.nodes[usize::from(n)]);
    let mut faults = Vec::new();
    for (k, at) in village.nodes.iter().enumerate() {
        if room_at(Vec2::from(*at)).is_none() && !village.narrows.contains(&(k as u16)) {
            faults.push(format!("node {k} at {at:?} stands in no room"));
        }
    }
    for [a, b] in &village.ways {
        if let Some((height, at)) = blocked(world, node(*a), node(*b)) {
            faults.push(format!(
                "the way {a}-{b} from {} to {} meets something {at:.2} m along at {height} m",
                node(*a),
                node(*b)
            ));
        }
    }
    for place in &village.places {
        for (k, spot) in place.spots.iter().enumerate() {
            let at = Vec2::from(spot.at);
            if room_at(at).is_none() {
                faults.push(format!("{} spot {k} at {at} stands in no room", place.name));
            }
            let by = node(spot.node.unwrap_or(place.node));
            if let Some((height, along)) = blocked(world, by, at) {
                faults.push(format!(
                    "{} spot {k}: the walk from {by} to {at} meets something {along:.2} m along at {height} m",
                    place.name
                ));
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

#[test]
#[ignore = "cooks the station; run in release with `just slice-check`"]
fn nobody_of_the_crew_walks_through_a_wall_or_a_fitting_in_a_week() {
    use ashlar_people_life::{ActivityId, Life};
    use integration_content::station::village;
    let village = village::village(sections(), |_| [1.3, 2.6], |name| name.len() as u64)
        .expect("the crew's village");
    let world = &worlds()[&Doors::Outer];
    let mut life = Life::new(village).expect("the crew's village holds together");
    let mut faults = Vec::new();
    for resident in 0..life.village().residents.len() {
        let name = life.village().residents[resident].name.clone();
        let start = life.time_of(1, 0.0);
        let mut last: Option<(Vec2, bool)> = None;
        // Every half second of a week, where the plan has them, and the line from the
        // half second before.
        for step in 0..(7 * 24 * 60 * 2) {
            let time = start + f64::from(step) * 0.5;
            let moment = life.moment(resident, time);
            let at = moment.at;
            let seen = moment.seen && !moment.doing.is(ActivityId::SLEEP);
            if let Some((before, was_seen)) = last
                && seen
                && was_seen
                && let Some((height, along)) = blocked(world, before, at)
            {
                faults.push(format!(
                    "{name} at {:.2} h goes from {before} to {at} through something {along:.2} m along at {height} m",
                    life.hour_at(time)
                ));
            }
            last = Some((at, seen));
        }
    }
    // One fault for each metre of the station where it happens.
    let mut seen = BTreeSet::new();
    faults.retain(|fault| {
        let key: String = fault
            .split(" goes from [")
            .nth(1)
            .and_then(|rest| rest.split(']').next())
            .map(|at| {
                at.split(", ")
                    .filter_map(|v| v.parse::<f32>().ok())
                    .map(|v| format!("{v:.0}"))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        seen.insert(key)
    });
    assert!(
        faults.is_empty(),
        "{} faults:\n{}",
        faults.len(),
        faults.join("\n")
    );
}
