//! The template game's walker over the cooked settlement, with no window and
//! no renderer: the walk from the spawn to the keep gate, the bridge, the
//! cottage's door and stair, and the keep's gate.
//!
//! The collision world is built from the cooked files as `colliders.rs` builds
//! it in the game: every chunk's terrain and props, and every structure at its
//! placement, through `CollisionWorld::add_cooked`. Joints stand still at
//! their `initial` position unless a test says otherwise. A walker steps at a
//! sixtieth of a second, steered at the point of its route 2 m ahead.
//!
//! The walks are `#[ignore]`d and meant for a release build: they read the
//! settlement `slice-stats` cooked under `target/budgets/slice/assets` when it
//! is there, and cook their own under `target/web-probe/slice-walk/assets`
//! when it is not. `just slice-check` runs them. The landmark test needs no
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
use bevy::math::{Affine3A, DVec3, Vec2, Vec3};
use integration_content::{CookOptions, settlement};
use integration_game::{
    landmarks,
    walk::{CollisionWorld, WalkInput, Walker, WalkerSettings},
};

/// A sixtieth of a second, as the game steps.
const DT: f32 = 1.0 / 60.0;

/// How far ahead along its route the walker is steered, metres.
const LOOK_AHEAD: f32 = 2.0;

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
        let root = if shared.join(&manifest).exists() {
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

/// The joints a test sets: `(structure file stem, instance, joint, where)`.
type Joints<'a> = &'a [(&'a str, &'a str, &'a str, At)];

/// The position of joint `index` of `cooked`, the structure at `path`.
fn position(cooked: &CookedBuilding, path: &str, index: usize, joints: Joints<'_>) -> f64 {
    let joint = &cooked.joints[index];
    let instance = &cooked.instances[joint.instance as usize].id;
    let set = joints.iter().find(|(stem, inst, id, _)| {
        path.ends_with(&format!("/{stem}.ashlar")) && inst == instance && *id == joint.id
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
    /// next 10 m, and answer the point `LOOK_AHEAD` beyond it.
    fn steer(&mut self, at: Vec2) -> Vec2 {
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
        self.along(self.progress + LOOK_AHEAD)
    }
}

/// The yaw that faces a walker at `from` towards `to`: zero looks along −Z.
fn yaw_towards(from: Vec2, to: Vec2) -> f32 {
    let d = to - from;
    (-d.x).atan2(-d.y)
}

/// Step `walker` along `route` until `done` holds or `seconds` pass,
/// calling `each` after every step. Answers the steps taken.
fn walk(
    world: &CollisionWorld,
    walker: &mut Walker,
    route: &mut Route,
    (run, seconds): (bool, f32),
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
        let goal = route.steer(at);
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
        (true, 70.0),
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
        (true, 20.0),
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
        (false, seconds),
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
        (false, 6.0),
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
