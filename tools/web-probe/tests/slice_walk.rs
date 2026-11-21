//! The template game's walker over the cooked settlement, with no window and
//! no renderer: the walk from the spawn to the keep gate, the bridge, the
//! cottage's door and stair, the keep's gate, and the houses.
//!
//! The collision world is built from the cooked files as `colliders.rs` builds
//! it in the game: every chunk's terrain and props, every structure at its
//! placement and every loose thing at its own, through
//! `CollisionWorld::add_cooked`. Joints stand still at
//! their `initial` position unless a test says otherwise. A walker steps at a
//! sixtieth of a second, steered at the point of its route 2 m ahead.
//!
//! The houses are walked into as well: every room of every house, through
//! every door and up every stair, steered at a point 0.8 m ahead so the
//! walker keeps to doorways; their front doors shut and open, their walls
//! and panes, and the green's adobe cottage.
//!
//! The walks are `#[ignore]`d and meant for a release build: they read the
//! settlement `slice-stats` cooked under `target/budgets/slice/assets` when it
//! is there and has the houses, and cook their own under
//! `target/web-probe/slice-walk/assets` when it is not. `just slice-check` runs them. The landmark test needs no
//! cook and runs with the rest of the suite.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "a test over cooked files, where a failure is the test failing, in renderer \
              coordinates and small counts, with a triangle's corners named as geometry names them"
)]
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use ashlar::{CookedBuilding, Pose, world::WorldManifest};
use ashlar_content::Content;
use bevy::math::{Affine3A, DVec2, DVec3, Vec2, Vec3};
use integration_content::{CookOptions, houses, settlement};
use integration_game::{
    landmarks,
    walk::{CollisionWorld, WalkInput, Walker, WalkerSettings},
};

/// A sixtieth of a second, as the game steps.
const DT: f32 = 1.0 / 60.0;

/// How far ahead along its route the walker is steered on the road, metres.
const LOOK_AHEAD: f32 = 2.0;

/// How far ahead it is steered indoors, where a doorway is 0.85 m wide.
const INDOOR_LOOK_AHEAD: f32 = 0.8;

fn target() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target"))
}

/// The cooked settlement: its asset root, its manifest and every file it
/// names, read once.
struct Settlement {
    manifest: WorldManifest,
    files: BTreeMap<String, CookedBuilding>,
}

fn settlement() -> &'static Settlement {
    static COOKED: OnceLock<Settlement> = OnceLock::new();
    COOKED.get_or_init(|| {
        let shared = target().join("budgets/slice/assets");
        let manifest = Path::new(integration_content::WORLD_DIR).join("manifest.world.ron");
        // The shared cook is used only when it is the settlement as it is
        // now, with its houses and their yards; an older one is cooked over.
        let current = std::fs::read_to_string(shared.join(&manifest))
            .is_ok_and(|text| text.contains("house-baker-yard"));
        let root = if current {
            shared
        } else {
            let own = target().join("web-probe/slice-walk/assets");
            let content = Content::new(&own)
                .threads(NonZeroUsize::new(3))
                .cache(Some(target().join("budgets/slice-cache")));
            integration_content::cook(
                &content,
                &CookOptions {
                    outputs: &[],
                    impostors: false,
                },
            )
            .unwrap();
            own
        };
        let text = std::fs::read_to_string(root.join(&manifest)).unwrap();
        let manifest = ashlar_world::parse_manifest_ron(&text).unwrap();
        let mut files = BTreeMap::new();
        for chunk in &manifest.chunks {
            let paths = std::iter::once(&chunk.terrain_asset).chain(
                chunk
                    .structures
                    .iter()
                    .chain(&chunk.props)
                    .map(|p| &p.asset),
            );
            for path in paths {
                files.entry(path.clone()).or_insert_with(|| {
                    CookedBuilding::read(&std::fs::read(root.join(path)).unwrap()).unwrap()
                });
            }
        }
        // And every loose thing's file the structures name, each read once.
        let things: Vec<String> = files
            .values()
            .flat_map(|cooked| cooked.things.iter().map(|thing| thing.asset.clone()))
            .collect();
        for path in things {
            files.entry(path.clone()).or_insert_with(|| {
                CookedBuilding::read(&std::fs::read(root.join(&path)).unwrap()).unwrap()
            });
        }
        Settlement { manifest, files }
    })
}

fn affine(pose: &Pose, scale: f64) -> Affine3A {
    Affine3A::from_scale_rotation_translation(
        Vec3::splat(scale as f32),
        pose.rotation.as_quat(),
        pose.translation.as_vec3(),
    )
}

/// Where a test puts a joint: shut, at its `initial`, or at its open limit.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Shut,
    Initial,
    Open,
}

/// The joints a test sets: `(structure file stem, instance, joint, where)`;
/// `"*"` for the instance or the joint names every one.
type Joints<'a> = &'a [(&'a str, &'a str, &'a str, At)];

/// The position of joint `index` of `cooked`, the structure at `path`.
fn position(cooked: &CookedBuilding, path: &str, index: usize, joints: Joints<'_>) -> f64 {
    let joint = &cooked.joints[index];
    let instance = &cooked.instances[joint.instance as usize].id;
    let set = joints.iter().find(|(stem, inst, id, _)| {
        path.ends_with(&format!("/{stem}.ashlar"))
            && (*inst == "*" || inst == instance)
            && (*id == "*" || *id == joint.id)
    });
    match set.map(|(.., at)| *at) {
        Some(At::Shut) => 0.0,
        Some(At::Open) => {
            let [low, high] = joint.kind.limits().expect("a door that opens has limits");
            if high.abs() >= low.abs() { high } else { low }
        }
        Some(At::Initial) | None => joint.initial,
    }
}

/// Everything the walker collides with, joints set by `joints`.
fn world(joints: Joints<'_>) -> CollisionWorld {
    let settlement = settlement();
    let settings = WalkerSettings::default();
    let mut world = CollisionWorld::new();
    let mut owner = 0;
    for chunk in &settlement.manifest.chunks {
        owner += 1;
        let terrain = &settlement.files[&chunk.terrain_asset];
        world.add_cooked(
            owner,
            terrain,
            affine(&Pose::at(chunk.terrain_translation), 1.0),
            |index| terrain.joints[index].initial,
            settings.soft_sphere,
        );
        for placed in chunk.structures.iter().chain(&chunk.props) {
            owner += 1;
            let cooked = &settlement.files[&placed.asset];
            world.add_cooked(
                owner,
                cooked,
                affine(&placed.pose(), placed.scale),
                |index| position(cooked, &placed.asset, index, joints),
                settings.soft_sphere,
            );
            // Its loose things, each a root of its own as the game spawns it.
            for thing in &cooked.things {
                owner += 1;
                let file = &settlement.files[&thing.asset];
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

/// The placement of the structure whose file is `<stem>.ashlar`, with its
/// cooked file.
fn structure(stem: &str) -> (Pose, &'static CookedBuilding) {
    let settlement = settlement();
    let placed = settlement
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| &chunk.structures)
        .find(|placed| placed.asset.ends_with(&format!("/{stem}.ashlar")))
        .unwrap_or_else(|| panic!("no structure {stem}"));
    (placed.pose(), &settlement.files[&placed.asset])
}

/// The world position of joint `instance/id` of a structure at position 0:
/// its pivot.
fn pivot(stem: &str, instance: &str, id: &str) -> Vec3 {
    let (pose, cooked) = structure(stem);
    let index = cooked
        .instances
        .iter()
        .position(|each| each.id == instance)
        .and_then(|at| cooked.joint_of(u32::try_from(at).unwrap(), id))
        .unwrap_or_else(|| panic!("{stem} has no joint {instance}/{id}"));
    let local = cooked.joint_pose(index, 0.0).translation;
    pose.transform_point(local).as_vec3()
}

fn flat(at: [f64; 2]) -> Vec2 {
    Vec2::new(at[0] as f32, at[1] as f32)
}

/// A route, and how far along it the walker has come.
struct Route {
    points: Vec<Vec2>,
    /// Metres along the route of the walker's nearest point, never going
    /// back.
    progress: f32,
}

impl Route {
    fn new(points: Vec<Vec2>) -> Self {
        Self {
            points,
            progress: 0.0,
        }
    }

    fn length(&self) -> f32 {
        self.points
            .windows(2)
            .map(|pair| pair[0].distance(pair[1]))
            .sum()
    }

    fn along(&self, distance: f32) -> Vec2 {
        let mut left = distance.max(0.0);
        for pair in self.points.windows(2) {
            let length = pair[0].distance(pair[1]);
            if left <= length && length > 0.0 {
                return pair[0].lerp(pair[1], left / length);
            }
            left -= length;
        }
        *self.points.last().unwrap()
    }

    /// Move `progress` to the nearest point of the route to `at` within the
    /// next 10 m, and answer the point `ahead` metres beyond it.
    fn steer(&mut self, at: Vec2, ahead: f32) -> Vec2 {
        let mut best = (f32::INFINITY, self.progress);
        let mut start = 0.0;
        for pair in self.points.windows(2) {
            let length = pair[0].distance(pair[1]);
            if length > 0.0 && start + length >= self.progress && start <= self.progress + 10.0 {
                let t = ((at - pair[0]).dot(pair[1] - pair[0]) / (length * length)).clamp(0.0, 1.0);
                let distance = at.distance(pair[0].lerp(pair[1], t));
                let s = start + t * length;
                if distance < best.0 && s >= self.progress {
                    best = (distance, s);
                }
            }
            start += length;
        }
        self.progress = best.1;
        self.along(self.progress + ahead)
    }
}

/// The yaw that faces a walker at `from` towards `to`: zero looks along −Z.
fn yaw_towards(from: Vec2, to: Vec2) -> f32 {
    let d = to - from;
    (-d.x).atan2(-d.y)
}

/// Step `walker` along `route`, steered at the point `ahead` metres on, until
/// `done` holds or `seconds` pass, calling `each` after every step. Answers
/// the steps taken.
fn walk(
    world: &CollisionWorld,
    walker: &mut Walker,
    route: &mut Route,
    (run, seconds, ahead): (bool, f32, f32),
    mut done: impl FnMut(&Walker) -> bool,
    mut each: impl FnMut(&Walker),
) -> usize {
    let settings = WalkerSettings::default();
    let steps = (seconds / DT).ceil() as usize;
    let end = *route.points.last().unwrap();
    for step in 0..steps {
        if done(walker) {
            return step;
        }
        let at = Vec2::new(walker.feet.x, walker.feet.z);
        let goal = route.steer(at, ahead);
        // Short of a few centimetres the walker would circle its goal.
        let input = if at.distance(end) < 0.15 {
            WalkInput::default()
        } else {
            walker.yaw = yaw_towards(at, goal);
            WalkInput {
                forward: 1.0,
                right: 0.0,
                run,
            }
        };
        walker.step(world, input, DT, &settings);
        each(walker);
    }
    steps
}

/// A walker standing on the terrain at `at`, facing along `towards`.
fn stand(world: &CollisionWorld, at: Vec2, towards: Vec2, lift: f32) -> Walker {
    let ground = world
        .ground_at(at.x, at.y)
        .expect("terrain under the start");
    Walker::new(
        Vec3::new(at.x, ground + lift, at.y),
        yaw_towards(at, towards),
    )
}

/// The highest point of `stem`'s level-0 surface straight below `from`, in
/// the world: a ray cast down through its drawn triangles.
fn surface_below(stem: &str, from: Vec3) -> Option<f32> {
    let (pose, cooked) = structure(stem);
    let local_from = pose.inverse().transform_point(from.as_dvec3());
    let mut best: Option<f64> = None;
    for piece in cooked.pieces(0) {
        let mesh = &cooked.meshes[piece.mesh as usize];
        let indices = mesh.indices.to_u32();
        let place = |index: u32| {
            let p = mesh.positions[index as usize];
            piece.pose.transform_point(DVec3::new(
                f64::from(p[0]),
                f64::from(p[1]),
                f64::from(p[2]),
            ))
        };
        for triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = [place(triangle[0]), place(triangle[1]), place(triangle[2])];
            if let Some(y) = vertical_hit(a, b, c, local_from.x, local_from.z)
                && y <= local_from.y
                && best.is_none_or(|b| y > b)
            {
                best = Some(y);
            }
        }
    }
    best.map(|y| {
        pose.transform_point(DVec3::new(local_from.x, y, local_from.z))
            .y as f32
    })
}

/// The height where the vertical line through `(x, z)` meets triangle `abc`.
fn vertical_hit(a: DVec3, b: DVec3, c: DVec3, x: f64, z: f64) -> Option<f64> {
    let (ab, ac) = (b - a, c - a);
    let det = ab.x * ac.z - ab.z * ac.x;
    if det.abs() < 1e-12 {
        return None;
    }
    let (px, pz) = (x - a.x, z - a.z);
    let u = (px * ac.z - pz * ac.x) / det;
    let v = (ab.x * pz - ab.z * px) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then_some(a.y + u * ab.y + v * ac.y)
}

// --------------------------------------------------------------------- tests

#[test]
fn the_game_and_the_content_agree_on_their_landmarks() {
    let close = |game: f32, content: f64, name: &str| {
        assert!(
            (f64::from(game) - content).abs() <= 1e-3,
            "{name}: the game has {game}, the content {content}"
        );
    };
    let pair = |game: [f32; 2], content: [f64; 2], name: &str| {
        close(game[0], content[0], name);
        close(game[1], content[1], name);
    };
    close(
        landmarks::LOAD_DISTANCE,
        f64::from(settlement::LOAD_DISTANCE),
        "LOAD_DISTANCE",
    );
    close(
        landmarks::UNLOAD_DISTANCE,
        f64::from(settlement::UNLOAD_DISTANCE),
        "UNLOAD_DISTANCE",
    );
    close(
        landmarks::FAR_DISTANCE,
        f64::from(settlement::FAR_DISTANCE),
        "FAR_DISTANCE",
    );
    pair(landmarks::SPAWN, settlement::SPAWN, "SPAWN");
    pair(landmarks::BRIDGE, settlement::BRIDGE, "BRIDGE");
    close(
        landmarks::BRIDGE_DECK,
        settlement::BRIDGE_DECK,
        "BRIDGE_DECK",
    );
    pair(landmarks::GREEN, settlement::GREEN, "GREEN");
    pair(landmarks::GREEN_DOOR, settlement::GREEN_DOOR, "GREEN_DOOR");
    pair(landmarks::COTTAGE, settlement::COTTAGE, "COTTAGE");
    pair(
        landmarks::COTTAGE_DOOR,
        settlement::COTTAGE_DOOR,
        "COTTAGE_DOOR",
    );
    pair(landmarks::KEEP, settlement::KEEP, "KEEP");
    pair(landmarks::KEEP_GATE, settlement::KEEP_GATE, "KEEP_GATE");
    // The keep's smoke hangs at the game's copy of its chimney top.
    for axis in 0..3 {
        close(
            landmarks::KEEP_CHIMNEY[axis],
            settlement::KEEP_CHIMNEY[axis],
            "KEEP_CHIMNEY",
        );
    }
    for (game, content) in landmarks::HOUSE_DOORS.iter().zip(houses::HOUSE_DOORS) {
        pair(*game, content, "HOUSE_DOORS");
    }
    assert_eq!(landmarks::HOUSE_VIEWS.len(), houses::VIEWS.len());
    for (game, content) in landmarks::HOUSE_VIEWS.iter().zip(houses::VIEWS) {
        assert_eq!(game.0, content.name);
        pair(game.1, content.at, content.name);
        pair(game.2, content.towards, content.name);
        assert_eq!(game.3, content.storey, "{}", content.name);
    }

    // The spawn faces along the walk's first leg.
    let facing = Vec2::new(-landmarks::SPAWN_YAW.sin(), -landmarks::SPAWN_YAW.cos());
    let leg = (flat(settlement::WALK[1]) - flat(settlement::WALK[0])).normalize();
    assert!(
        facing.dot(leg) > 0.999,
        "SPAWN_YAW faces {facing}, the walk leaves along {leg}"
    );

    // The world the content step writes streams at the game's distances.
    let spec = settlement::spec();
    close(
        landmarks::LOAD_DISTANCE,
        f64::from(spec.stream_load_distance),
        "the spec's load distance",
    );
    close(
        landmarks::UNLOAD_DISTANCE,
        f64::from(spec.stream_unload_distance),
        "the spec's unload distance",
    );
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn the_walker_runs_from_the_spawn_to_the_keep_gate_on_its_feet() {
    let world = world(&[]);
    let mut route = Route::new(settlement::WALK.iter().map(|&at| flat(at)).collect());
    let gate = flat(settlement::KEEP_GATE);
    let mut walker = stand(&world, route.points[0], route.points[1], 0.05);
    let snap = WalkerSettings::default().snap;
    let (mut steps, mut grounded) = (0usize, 0usize);
    // The most the feet fell in one step that began on the ground, and
    // where. A walker on the ground goes down a stair or off a kerb by at
    // most `snap` a step; a fall through a floor or a deck drops further.
    // The feet can never be below the terrain after a step, which lifts them
    // onto it, so that is no test.
    let (mut previous, mut worst_drop, mut dropped_at) = (None::<(Vec3, bool)>, 0.0f32, Vec3::ZERO);
    // The longest the walker was off the ground, in steps. A fall through
    // a floor starts slowly, so its first steps drop little; it cannot be
    // short as well.
    let (mut airborne, mut longest_airborne) = (0usize, 0usize);
    let taken = walk(
        &world,
        &mut walker,
        &mut route,
        (true, 70.0, LOOK_AHEAD),
        |walker| Vec2::new(walker.feet.x, walker.feet.z).distance(gate) < 2.0,
        |walker| {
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
            airborne = if walker.grounded { 0 } else { airborne + 1 };
            longest_airborne = longest_airborne.max(airborne);
        },
    );
    let at = Vec2::new(walker.feet.x, walker.feet.z);
    eprintln!(
        "the run took {:.1} s over {:.0} m and ended {:.2} m from the gate at {}; grounded on \
         {grounded} of {steps} steps; at worst {worst_drop:.3} m down in a step from the ground, \
         to {dropped_at}; at most {longest_airborne} steps in a row off the ground",
        taken as f32 * DT,
        route.length(),
        at.distance(gate),
        walker.feet,
    );
    assert!(
        at.distance(gate) < 2.0,
        "after 70 s the walker stands at {} ({:.1} m along the route), {:.1} m from the gate",
        walker.feet,
        route.progress,
        at.distance(gate)
    );
    let share = grounded as f32 / steps.max(1) as f32;
    assert!(share >= 0.95, "grounded on {:.1} % of steps", share * 100.0);
    assert!(
        worst_drop <= snap + 0.02,
        "the feet dropped {worst_drop:.3} m in one step from the ground, to {dropped_at}"
    );
    // A fifth of a second, a free fall of 0.2 m.
    assert!(
        longest_airborne <= 12,
        "the walker was off the ground {longest_airborne} steps in a row"
    );
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn the_walker_crosses_the_bridge_on_its_deck() {
    let world = world(&[]);
    let west = flat(settlement::bridge_along(-20.0));
    let east = flat(settlement::bridge_along(20.0));
    let mut route = Route::new(vec![west, east]);
    let mut walker = stand(&world, west, east, 0.05);
    // The span: the deck, which meets the road 9 m either side of the middle.
    let span = |feet: Vec3| {
        (feet.x - settlement::BRIDGE[0] as f32).abs() <= ashlar_showcase::hamlet::BRIDGE_END as f32
    };
    let deck = settlement::BRIDGE_DECK as f32;
    let (mut on_span, mut lowest) = (0, f32::INFINITY);
    let (mut above_surface, mut below_surface) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut highest = f32::NEG_INFINITY;
    walk(
        &world,
        &mut walker,
        &mut route,
        (true, 20.0, LOOK_AHEAD),
        |walker| Vec2::new(walker.feet.x, walker.feet.z).distance(east) < 0.5,
        |walker| {
            if !span(walker.feet) {
                return;
            }
            on_span += 1;
            lowest = lowest.min(walker.feet.y);
            highest = highest.max(walker.feet.y);
            let surface = surface_below("stone-bridge", walker.feet + Vec3::Y * 0.5)
                .expect("the deck is under the walker over the span");
            above_surface = above_surface.max(walker.feet.y - surface);
            below_surface = below_surface.max(surface - walker.feet.y);
        },
    );
    eprintln!(
        "{on_span} steps on the span; feet from {lowest:.3} to {highest:.3} m against a deck of \
         {deck} m at its ends; at worst {above_surface:.3} m over the drawn deck and \
         {below_surface:.3} m under it"
    );
    assert!(
        on_span > 100,
        "the walker spent {on_span} steps on the span"
    );
    assert!(
        Vec2::new(walker.feet.x, walker.feet.z).distance(east) < 0.5,
        "the walker stopped at {}",
        walker.feet
    );
    assert!(
        lowest >= deck - 0.1,
        "the feet dropped to {lowest:.3} m, under the deck's {deck} m"
    );
    // The deck crowns 0.7 m over its ends, so the walker is held to the deck
    // the bridge draws. Its proxy is convex, so over the deck's sag near each
    // end the walker rides a little above it, and never sinks into it.
    assert!(
        above_surface <= 0.1,
        "the feet rode {above_surface:.3} m over the deck the bridge draws"
    );
    assert!(
        below_surface <= 0.02,
        "the feet sank {below_surface:.3} m into the deck the bridge draws"
    );
}

/// Walk from `from` along `towards` for `metres` at a walk, with `joints`
/// set, and answer where the walker ended.
fn walk_in(joints: Joints<'_>, from: Vec2, towards: Vec2, seconds: f32) -> Walker {
    let world = world(joints);
    let mut route = Route::new(vec![from, towards]);
    let mut walker = stand(&world, from, towards, 0.05);
    walk(
        &world,
        &mut walker,
        &mut route,
        (false, seconds, LOOK_AHEAD),
        |_| false,
        |_| {},
    );
    walker
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn the_cottage_door_stops_the_walker_shut_and_lets_it_in_open() {
    let door = pivot("timber-cottage", "doors", "front-door");
    let from = flat(settlement::COTTAGE_DOOR);
    // Inward is +Z: the cottage's front faces −Z at a yaw of zero.
    let inside = from + Vec2::new(0.0, 6.0);
    let shut = walk_in(
        &[("timber-cottage", "doors", "front-door", At::Shut)],
        from,
        inside,
        8.0,
    );
    let open = walk_in(
        &[("timber-cottage", "doors", "front-door", At::Open)],
        from,
        inside,
        8.0,
    );
    let (pose, cooked) = structure("timber-cottage");
    let room = |walker: &Walker| {
        let local = pose
            .inverse()
            .transform_point((walker.feet + Vec3::Y * 0.3).as_dvec3());
        cooked
            .rooms
            .iter()
            .find(|room| room.contains(local))
            .map(|room| room.id.clone())
    };
    eprintln!(
        "the door's hinge stands at {door}; shut, the walker ended at {} in {:?}; open, at {} \
         in {:?}; rooms {:?}",
        shut.feet,
        room(&shut),
        open.feet,
        room(&open),
        cooked.rooms.iter().map(|room| &room.id).collect::<Vec<_>>()
    );
    assert!(
        shut.feet.z < door.z - 0.2,
        "shut, the walker reached z = {:.2}, past the door at {:.2}",
        shut.feet.z,
        door.z
    );
    assert_eq!(room(&shut), None, "shut, the walker is outside");
    let hall = room(&open);
    assert!(
        hall.as_deref().is_some_and(|id| id.ends_with("hall")),
        "open, the walker ended at {} in {hall:?}",
        open.feet
    );
    assert!(open.feet.z > door.z + 1.0);
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn the_walker_climbs_the_cottage_stair() {
    let (pose, cooked) = structure("timber-cottage");
    // The flight's proxy is one hull, a ramp under the nosings: its lowest
    // edge is the foot of the flight and its highest the head.
    let points: Vec<Vec3> = cooked
        .colliders()
        .into_iter()
        .filter(|collider| collider.instance == "stair")
        .flat_map(|collider| collider.solid.vertices)
        .map(|p| pose.transform_point(p).as_vec3())
        .collect();
    let floor = points.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let top = points.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
    let centre_of = |pick: &dyn Fn(f32) -> bool| {
        let picked: Vec<Vec2> = points
            .iter()
            .filter(|p| pick(p.y))
            .map(|p| Vec2::new(p.x, p.z))
            .collect();
        picked.iter().copied().sum::<Vec2>() / picked.len() as f32
    };
    let base = centre_of(&|y| y < floor + 0.01);
    let head_edge = centre_of(&|y| y > top - 0.01);
    let up = (head_edge - base).normalize();
    let foot = base - up * 0.6;
    let head = head_edge + up * 0.8;
    let upper = cooked
        .rooms
        .iter()
        .find(|room| room.id.ends_with("landing"))
        .map(|room| pose.transform_point(room.pose.translation).y as f32)
        .expect("the cottage has a landing");
    eprintln!(
        "the stair's proxy rises from {floor:.3} m at {base} to {top:.3} m at {head_edge}; the \
         walk runs from {foot} to {head}; the landing's floor is at {upper:.3} m"
    );
    let world = world(&[]);
    let mut route = Route::new(vec![foot, head]);
    let mut walker = Walker::new(
        Vec3::new(foot.x, floor + 0.2, foot.y),
        yaw_towards(foot, head),
    );
    // Drop it onto the hall's floor first.
    let settings = WalkerSettings::default();
    for _ in 0..30 {
        walker.step(&world, WalkInput::default(), DT, &settings);
    }
    walk(
        &world,
        &mut walker,
        &mut route,
        (false, 6.0, LOOK_AHEAD),
        |_| false,
        |_| {},
    );
    eprintln!("after 6 s the walker stands at {}", walker.feet);
    assert!(
        (walker.feet.y - upper).abs() <= 0.05,
        "the walker ended at {:.3} m, the landing is at {upper:.3} m",
        walker.feet.y
    );
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn the_keep_gate_blocks_shut_and_passes_open() {
    let west = pivot("keep-yard", "gate", "leaf-west");
    let east = pivot("keep-yard", "gate", "leaf-east");
    let gate_x = f32::midpoint(west.x, east.x);
    let from = flat(settlement::KEEP_GATE);
    // The gate faces west, so inward is +X.
    let inside = from + Vec2::new(6.0, 0.0);
    let leaves = |at: At| {
        [
            ("keep-yard", "gate", "leaf-west", at),
            ("keep-yard", "gate", "leaf-east", at),
        ]
    };
    let shut = walk_in(&leaves(At::Shut), from, inside, 8.0);
    let open = walk_in(&leaves(At::Initial), from, inside, 8.0);
    eprintln!(
        "the gate's hinges stand at {west} and {east}; shut, the walker ended at {}; at their \
         initial positions, at {}",
        shut.feet, open.feet
    );
    assert!(
        shut.feet.x < gate_x - 0.2,
        "shut, the walker reached x = {:.2}, past the gate at {gate_x:.2}",
        shut.feet.x
    );
    assert!(
        open.feet.x > gate_x + 1.0,
        "open, the walker stopped at x = {:.2}, short of the gate at {gate_x:.2}",
        open.feet.x
    );
}

// ---------------------------------------------------------------- the houses

/// The four houses, generated and furnished as the content step builds them,
/// for their plans: rooms, doors, stairs and the free floor in each room.
fn house_plans() -> &'static [houses::House] {
    static HOUSES: OnceLock<Vec<houses::House>> = OnceLock::new();
    HOUSES.get_or_init(|| houses::houses().unwrap())
}

/// The cooked room of `cooked` placed at `pose` that `feet` stand in, by id.
fn room_of(pose: &Pose, cooked: &CookedBuilding, feet: Vec3) -> Option<String> {
    let local = pose
        .inverse()
        .transform_point((feet + Vec3::Y * 0.3).as_dvec3());
    cooked
        .rooms
        .iter()
        .find(|room| room.contains(local))
        .map(|room| room.id.clone())
}

/// A point `metres` into `room` from the middle of `door`, on the room's
/// floor, in the building's frame. The door's centre is on the room line;
/// for a door between two rooms that is the middle of the partition.
fn beside(
    door: &ashlar::layout::DoorOutcome,
    room: &str,
    metres: f64,
    report: &ashlar::layout::LayoutReport,
) -> DVec3 {
    let sign = if door.rooms[0].as_deref() == Some(room) {
        1.0
    } else {
        -1.0
    };
    let floor = report
        .rooms
        .iter()
        .find(|r| r.id == room)
        .map_or(0.0, |r| r.floor);
    DVec3::new(
        door.at[0] + sign * door.normal[0] * metres,
        floor,
        door.at[1] + sign * door.normal[1] * metres,
    )
}

/// The route through every room of `house`, building frame: from outside
/// its street door in, depth first through every door and up every stair,
/// to each room's approach points, and back out. A door is crossed by points
/// 0.55 m either side of its middle; a stair by its foot, the two ends of its
/// half landing and its head.
#[allow(
    clippy::items_after_statements,
    reason = "the depth-first visit sits beside the lookups it closes over"
)]
fn house_route(house: &houses::House) -> Vec<DVec3> {
    let report = &house.generated.report;
    let street = house.street_door();
    let entrance = street.rooms[0].clone().unwrap();
    let approach = |room: &str| -> Vec<DVec3> {
        house
            .furnished
            .rooms
            .iter()
            .find(|r| r.id == room)
            .map(|r| r.approach.iter().map(|&p| DVec3::from(p)).collect())
            .unwrap_or_default()
    };
    fn visit(
        room: &str,
        house: &houses::House,
        approach: &dyn Fn(&str) -> Vec<DVec3>,
        seen: &mut Vec<String>,
        route: &mut Vec<DVec3>,
    ) {
        let report = &house.generated.report;
        seen.push(room.to_owned());
        let home = approach(room);
        route.extend(home.iter().copied());
        let back_home = |route: &mut Vec<DVec3>| route.extend(home.first().copied());
        for door in &report.doors {
            let [Some(a), Some(b)] = &door.rooms else {
                continue;
            };
            let other = if a == room {
                b
            } else if b == room {
                a
            } else {
                continue;
            };
            if seen.contains(other) {
                continue;
            }
            route.push(beside(door, room, 0.55, report));
            route.push(beside(door, other, 0.55, report));
            visit(other, house, approach, seen, route);
            route.push(beside(door, other, 0.55, report));
            route.push(beside(door, room, 0.55, report));
            back_home(route);
        }
        for link in &report.stair_links {
            if link.lower != room || seen.contains(&link.upper) {
                continue;
            }
            // Up the first flight to the landing, across it, and up the
            // second flight to the head; the flights run along whichever
            // axis the foot is farther from the landing on.
            let along_z =
                (link.landing.z - link.foot.z).abs() >= (link.landing.x - link.foot.x).abs();
            let turn = |end: DVec3| {
                if along_z {
                    DVec3::new(end.x, link.landing.y, link.landing.z)
                } else {
                    DVec3::new(link.landing.x, link.landing.y, end.z)
                }
            };
            let up = [link.foot, turn(link.foot), turn(link.head), link.head];
            route.extend(up);
            visit(&link.upper, house, approach, seen, route);
            route.extend(up.iter().rev());
            back_home(route);
        }
    }
    let outside = beside(street, &entrance, -0.95, report);
    let inside = beside(street, &entrance, 0.55, report);
    let mut route = vec![outside, inside];
    let mut seen = Vec::new();
    visit(&entrance, house, &approach, &mut seen, &mut route);
    route.extend([inside, outside]);
    let doorstep = house.doorstep_plan();
    route.push(DVec3::new(doorstep[0], 0.0, doorstep[1]));
    around_leaves(house, &route)
}

/// `route` with a point added past the free end of every open leaf a leg
/// would walk through. An open leaf stands square to its wall, its width
/// into the room from its hinge, and a straight leg between two doors of a
/// narrow hall can run into the street door standing open in it.
fn around_leaves(house: &houses::House, route: &[DVec3]) -> Vec<DVec3> {
    let report = &house.generated.report;
    let leaves: Vec<(DVec2, DVec2, f64)> = report
        .doors
        .iter()
        .filter_map(|door| {
            let leaf = door.leaf.as_ref()?;
            let sign = if door.rooms[0].as_deref() == Some(leaf.into.as_str()) {
                1.0
            } else {
                -1.0
            };
            let floor = report
                .rooms
                .iter()
                .find(|r| r.id == leaf.into)
                .map_or(0.0, |r| r.floor);
            let hinge = DVec2::from(leaf.hinge);
            let into = DVec2::from(door.normal) * sign;
            Some((hinge, into * door.width, floor))
        })
        .collect();
    let segment_gap = |a: DVec2, b: DVec2, c: DVec2, d: DVec2| -> f64 {
        let point = |p: DVec2, s: DVec2, e: DVec2| {
            let se = e - s;
            let t = ((p - s).dot(se) / se.length_squared().max(1e-12)).clamp(0.0, 1.0);
            p.distance(s + se * t)
        };
        let cross = |o: DVec2, p: DVec2, q: DVec2| (p - o).perp_dot(q - o);
        let crosses = cross(a, b, c).signum() != cross(a, b, d).signum()
            && cross(c, d, a).signum() != cross(c, d, b).signum();
        if crosses {
            0.0
        } else {
            point(a, c, d)
                .min(point(b, c, d))
                .min(point(c, a, b))
                .min(point(d, a, b))
        }
    };
    let mut out = vec![route[0]];
    for pair in route.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (a2, b2) = (DVec2::new(a.x, a.z), DVec2::new(b.x, b.z));
        for (hinge, leaf, floor) in &leaves {
            if (a.y - floor).abs() > 1.0 || (b.y - floor).abs() > 1.0 {
                continue;
            }
            if segment_gap(a2, b2, *hinge, *hinge + *leaf) < 0.35 {
                let past = *hinge + *leaf + leaf.normalize() * 0.5;
                out.push(DVec3::new(past.x, *floor, past.y));
            }
        }
        out.push(b);
    }
    out
}

/// Walk `walker` through `points`, world `[x, z]`, leg by leg at a walk,
/// steered 0.8 m ahead, each leg done within 0.25 m of its end or after 15 s;
/// stop when `seconds` are spent. Answers whether every leg was finished.
fn walk_legs(
    world: &CollisionWorld,
    walker: &mut Walker,
    points: &[Vec2],
    seconds: f32,
    mut each: impl FnMut(&Walker),
) -> bool {
    let mut left = seconds;
    for pair in points.windows(2) {
        let end = pair[1];
        let mut route = Route::new(vec![pair[0], end]);
        let steps = walk(
            world,
            walker,
            &mut route,
            (false, 15.0_f32.min(left), INDOOR_LOOK_AHEAD),
            |walker| Vec2::new(walker.feet.x, walker.feet.z).distance(end) < 0.25,
            &mut each,
        );
        left -= steps as f32 * DT;
        if Vec2::new(walker.feet.x, walker.feet.z).distance(end) >= 0.25 {
            return false;
        }
        if left <= 0.0 {
            return false;
        }
    }
    true
}

/// Every joint of every house open.
const HOUSES_OPEN: [(&str, &str, &str, At); 5] = [
    ("house-baker", "*", "*", At::Open),
    ("house-stone", "*", "*", At::Open),
    ("house-cottage", "*", "*", At::Open),
    ("house-brick", "*", "*", At::Open),
    ("green", "*", "*", At::Open),
];

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn the_walker_enters_every_room_of_every_house() {
    let world = world(&HOUSES_OPEN);
    let snap = WalkerSettings::default().snap;
    let mut failures = Vec::new();
    for house in house_plans() {
        let stem = house.site.id;
        let (pose, cooked) = structure(stem);
        let points: Vec<Vec2> = house_route(house)
            .into_iter()
            .map(|p| {
                let w = pose.transform_point(p);
                Vec2::new(w.x as f32, w.z as f32)
            })
            .collect();
        let doorstep = *points.last().unwrap();
        let mut walker = stand(&world, doorstep, points[0], 0.05);
        // Settle on the doorstep.
        for _ in 0..30 {
            walker.step(&world, WalkInput::default(), DT, &WalkerSettings::default());
        }
        let mut stood: BTreeMap<String, (usize, usize)> = cooked
            .rooms
            .iter()
            .map(|room| (room.id.clone(), (0, 0)))
            .collect();
        let (mut steps, mut grounded) = (0usize, 0usize);
        let (mut previous, mut worst_drop, mut dropped_at) =
            (None::<(Vec3, bool)>, 0.0f32, Vec3::ZERO);
        let finished = walk_legs(&world, &mut walker, &points, 120.0, |walker| {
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
            let here = room_of(&pose, cooked, walker.feet);
            for (id, (run, best)) in &mut stood {
                if here.as_deref() == Some(id.as_str()) {
                    *run += 1;
                    *best = (*best).max(*run);
                } else {
                    *run = 0;
                }
            }
        });
        let missed: Vec<&String> = stood
            .iter()
            .filter(|(_, (_, best))| *best < 10)
            .map(|(id, _)| id)
            .collect();
        let share = grounded as f32 / steps.max(1) as f32;
        let end = Vec2::new(walker.feet.x, walker.feet.z);
        eprintln!(
            "{stem}: {} legs in {:.1} s, finished {finished}, ended {:.2} m from the doorstep; \
             grounded {:.1} %; worst drop {worst_drop:.3} m to {dropped_at}; rooms {:?}",
            points.len() - 1,
            steps as f32 * DT,
            end.distance(doorstep),
            share * 100.0,
            stood
                .iter()
                .map(|(id, (_, best))| (id.as_str(), *best))
                .collect::<Vec<_>>()
        );
        if !finished || end.distance(doorstep) > 0.5 {
            failures.push(format!("{stem}: stuck at {} ({finished})", walker.feet));
        }
        if !missed.is_empty() {
            failures.push(format!("{stem}: never stood in {missed:?}"));
        }
        if share < 0.95 {
            failures.push(format!("{stem}: grounded on {:.1} %", share * 100.0));
        }
        if worst_drop > snap + 0.02 {
            failures.push(format!("{stem}: dropped {worst_drop:.3} m to {dropped_at}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The middle of `house`'s street door on its room line and the unit
/// normal into the house, in the world.
fn street_door_in_world(house: &houses::House) -> (Vec2, Vec2) {
    let (pose, _) = structure(house.site.id);
    let door = house.street_door();
    let at = pose.transform_point(DVec3::new(door.at[0], 0.0, door.at[1]));
    let n = pose.rotation * DVec3::new(door.normal[0], 0.0, door.normal[1]);
    (
        Vec2::new(at.x as f32, at.z as f32),
        Vec2::new(n.x as f32, n.z as f32).normalize(),
    )
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn every_house_front_door_stops_the_walker_shut() {
    for house in house_plans() {
        let stem = house.site.id;
        let joint = house.street_door().id.as_str();
        let (pose, cooked) = structure(stem);
        let (door, inward) = street_door_in_world(house);
        let from = flat(house.doorstep());
        let to = door + inward * 3.0;
        let shut = walk_in(&[(stem, "*", joint, At::Shut)], from, to, 8.0);
        let open = walk_in(&[(stem, "*", joint, At::Open)], from, to, 8.0);
        let depth = |walker: &Walker| (Vec2::new(walker.feet.x, walker.feet.z) - door).dot(inward);
        let entrance = house.street_door().rooms[0].clone().unwrap();
        eprintln!(
            "{stem}: shut, {:.2} m past the room line; open, {:.2} m, in {:?}",
            depth(&shut),
            depth(&open),
            room_of(&pose, cooked, open.feet)
        );
        // The leaf's outer face is 65 mm outside the room line.
        assert!(
            depth(&shut) <= -0.065 - 0.2,
            "{stem}: shut, the walker reached {:.2} m past the room line",
            depth(&shut)
        );
        assert_eq!(
            room_of(&pose, cooked, open.feet).as_deref(),
            Some(entrance.as_str()),
            "{stem}: open, the walker ended at {}",
            open.feet
        );
    }
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn house_walls_and_panes_hold_the_walker_in() {
    let world = world(&HOUSES_OPEN);
    let mut failures = Vec::new();
    for house in house_plans() {
        let stem = house.site.id;
        let (pose, cooked) = structure(stem);
        let [low, high] = house.spec.footprint.bounds();
        for room in &house.furnished.rooms {
            let Some(&start) = room.approach.first() else {
                continue;
            };
            let start = DVec3::from(start);
            // Toward the room's nearest window, through its pane; for a room
            // with none, toward the nearest side of the footprint's bounds,
            // which every room of these houses touches. Not toward the
            // nearest wall as such: the hall's is the one with the open
            // street door in it.
            let report = &house.generated.report;
            // Whether walking from `start` along `out` passes through one of
            // the room's doors.
            let through_door = |out: DVec3| {
                report.doors.iter().any(|door| {
                    door.rooms.iter().flatten().any(|r| r == &room.id) && {
                        let at = DVec3::new(door.at[0], start.y, door.at[1]);
                        let t = (at - start).dot(out).max(0.0);
                        (start + out * t).distance(at) < 0.8
                    }
                })
            };
            let window = report
                .windows
                .iter()
                .filter(|w| w.rooms[0].as_deref() == Some(room.id.as_str()))
                .map(|w| DVec3::new(w.at[0], start.y, w.at[1]))
                .min_by(|a, b| a.distance(start).total_cmp(&b.distance(start)));
            let out = window.map_or_else(
                || {
                    let sides = [
                        (start.x - low.x, DVec3::NEG_X),
                        (high.x - start.x, DVec3::X),
                        (start.z - low.y, DVec3::NEG_Z),
                        (high.y - start.z, DVec3::Z),
                    ];
                    let mut sides = sides.to_vec();
                    sides.sort_by(|a, b| a.0.total_cmp(&b.0));
                    sides
                        .iter()
                        .find(|side| !through_door(side.1))
                        .unwrap_or(&sides[0])
                        .1
                },
                |at| (at - start).normalize(),
            );
            let from = pose.transform_point(start);
            let to = pose.transform_point(start + out * 8.0);
            let from2 = Vec2::new(from.x as f32, from.z as f32);
            let to2 = Vec2::new(to.x as f32, to.z as f32);
            let mut walker = Walker::new(from.as_vec3() + Vec3::Y * 0.1, yaw_towards(from2, to2));
            for _ in 0..20 {
                walker.step(&world, WalkInput::default(), DT, &WalkerSettings::default());
            }
            let mut route = Route::new(vec![from2, to2]);
            walk(
                &world,
                &mut walker,
                &mut route,
                (false, 3.0, INDOOR_LOOK_AHEAD),
                |_| false,
                |_| {},
            );
            let ended = room_of(&pose, cooked, walker.feet);
            // A stair core's two rooms are one well: walking at a window
            // across it can take the walker down the flight, and that is
            // still inside the house.
            let core = |id: &str| id.starts_with("stair-");
            let held = ended.as_deref() == Some(room.id.as_str())
                || (core(&room.id) && ended.as_deref().is_some_and(core));
            if !held {
                failures.push(format!(
                    "{stem}/{}: walking {out} from {from} ended at {} in {ended:?}",
                    room.id, walker.feet
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn the_adobe_cottage_lets_the_walker_in() {
    let (pose, cooked) = structure("green");
    let from = flat(settlement::GREEN_DOOR);
    let facing = settlement::green_door_facing();
    // Into the cottage is against the way its door faces.
    let to = from - Vec2::new(facing[0] as f32, facing[1] as f32) * 4.0;
    let shut = walk_in(&[("green", "cottage", "door", At::Shut)], from, to, 8.0);
    let open = walk_in(&[("green", "cottage", "door", At::Open)], from, to, 8.0);
    eprintln!(
        "the adobe cottage: shut, the walker ended at {} in {:?}; open, at {} in {:?}",
        shut.feet,
        room_of(&pose, cooked, shut.feet),
        open.feet,
        room_of(&pose, cooked, open.feet)
    );
    assert_eq!(
        room_of(&pose, cooked, shut.feet),
        None,
        "shut, the walker is inside"
    );
    assert_eq!(
        room_of(&pose, cooked, open.feet).as_deref(),
        Some(integration_content::kit::ROOM),
        "open, the walker is outside"
    );
}

/// Every yard gate in the world: the structure's stem, the joint ids of its
/// leaves and the middle of the opening, between the leaves' hinges.
fn gates() -> Vec<(String, Vec<String>, Vec2)> {
    let settlement = settlement();
    let mut out: BTreeMap<(String, String), (Vec<String>, Vec<Vec3>)> = BTreeMap::new();
    for placed in settlement
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| &chunk.structures)
    {
        if !placed.asset.ends_with("-yard.ashlar") {
            continue;
        }
        let stem = placed
            .asset
            .rsplit('/')
            .next()
            .unwrap()
            .trim_end_matches(".ashlar");
        let cooked = &settlement.files[&placed.asset];
        for (index, joint) in cooked.joints.iter().enumerate() {
            let Some(name) = joint.id.strip_prefix("gate-") else {
                continue;
            };
            // `gate-{id}`, or `gate-{id}-a` and `-b` for a pair of leaves.
            let gate = name
                .strip_suffix("-a")
                .or_else(|| name.strip_suffix("-b"))
                .unwrap_or(name);
            let hinge = placed
                .pose()
                .transform_point(cooked.joint_pose(index, 0.0).translation)
                .as_vec3();
            let entry = out.entry((stem.to_owned(), gate.to_owned())).or_default();
            entry.0.push(joint.id.clone());
            entry.1.push(hinge);
        }
    }
    out.into_iter()
        .map(|((stem, _), (ids, hinges))| {
            let middle = hinges.iter().copied().sum::<Vec3>() / hinges.len() as f32;
            (stem, ids, Vec2::new(middle.x, middle.z))
        })
        .collect()
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn the_walker_reaches_every_gate_and_opens_it() {
    let gates = gates();
    assert!(gates.len() >= 4, "only {} yard gates", gates.len());
    let mut failures = Vec::new();
    for (stem, ids, middle) in &gates {
        let house = stem.trim_end_matches("-yard");
        let doorstep = flat(
            house_plans()
                .iter()
                .find(|each| each.site.id == house)
                .unwrap_or_else(|| panic!("no house for {stem}"))
                .doorstep(),
        );
        // Out along the way through the gate, 3 m from its middle.
        let out = (*middle - doorstep).normalize();
        let from = *middle + out * 3.0;
        let joints: Vec<(&str, &str, &str, At)> = ids
            .iter()
            .map(|id| (stem.as_str(), "*", id.as_str(), At::Shut))
            .collect();
        let shut = walk_in(&joints, from, doorstep, 8.0);
        let shut_left = Vec2::new(shut.feet.x, shut.feet.z).distance(doorstep);
        let open: Vec<(&str, &str, &str, At)> = ids
            .iter()
            .map(|id| (stem.as_str(), "*", id.as_str(), At::Open))
            .collect();
        let opened = walk_in(&open, from, doorstep, 12.0);
        let open_left = Vec2::new(opened.feet.x, opened.feet.z).distance(doorstep);
        eprintln!(
            "{stem} {ids:?}: shut it stops {shut_left:.2} m from the doorstep, open {open_left:.2} m"
        );
        if shut_left < 1.0 {
            failures.push(format!("{stem}: the shut gate let the walker through"));
        }
        if open_left > 0.5 {
            failures.push(format!(
                "{stem}: stuck {open_left:.2} m short with the gate open"
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn the_walker_walks_the_common_and_round_the_well() {
    use integration_content::streets::{NOTICE_BOARD, STALL, WELL};
    let world = world(&[]);
    let well = flat(WELL);
    // From the green's spur by the stones, to the well's front, round it
    // 1.7 m from its middle (inside the benches by the lamp, over the bucket
    // by the well, which is lower than a step), to the stall's front and down
    // to the notice board.
    let mut points = vec![flat([
        settlement::GREEN[0] + 8.0,
        settlement::GREEN[1] - 4.0,
    ])];
    points.push(well + Vec2::new(0.0, -1.7));
    for k in 0..=8 {
        let a = std::f32::consts::TAU * k as f32 / 8.0 - std::f32::consts::FRAC_PI_2;
        points.push(well + Vec2::new(a.cos(), a.sin()) * 1.7);
    }
    points.push(flat(STALL) + Vec2::new(0.0, -2.6));
    // Back east past the well's far side to the spur, and down it.
    points.push(flat([
        settlement::GREEN[0] + 7.0,
        settlement::GREEN[1] - 6.0,
    ]));
    points.push(flat(NOTICE_BOARD) + Vec2::new(1.5, -1.6));
    let mut walker = stand(&world, points[0], points[1], 0.05);
    for _ in 0..30 {
        walker.step(&world, WalkInput::default(), DT, &WalkerSettings::default());
    }
    let mut grounded = (0usize, 0usize);
    let finished = walk_legs(&world, &mut walker, &points, 90.0, |walker| {
        grounded.0 += 1;
        grounded.1 += usize::from(walker.grounded);
    });
    let share = grounded.1 as f32 / grounded.0.max(1) as f32;
    eprintln!(
        "the common: {} legs, finished {finished}, at {}, grounded {:.1} %",
        points.len() - 1,
        walker.feet,
        share * 100.0
    );
    assert!(
        finished,
        "the walker stuck on the common at {}",
        walker.feet
    );
    assert!(share > 0.95, "grounded on {:.1} %", share * 100.0);
}
