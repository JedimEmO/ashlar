//! The template game's walker and the city's people over the cooked
//! metropolis, with no window and no renderer: the game's numbers are the
//! content's; the walker goes from the spawn up the pavement, over a
//! crossing and to the landmark's door, stopped by the door shut and let in
//! by it open; and no way the people walk runs through a wall, a lamp or a
//! stall.
//!
//! The landmark and glow tests need no cook and run with the rest of the
//! suite. The rest are `#[ignore]`d and meant for a release build: they
//! cook the metropolis under `target/web-probe/metropolis-walk/assets`,
//! with no maps and through the cache `slice-stats` shares, and `just
//! slice-check` runs them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "a test over cooked files, where a failure is the test failing, in renderer \
              coordinates and small counts"
)]
mod common;

use std::sync::OnceLock;

use ashlar::{CookedBuilding, Pose};
use bevy::math::{Vec2, Vec3};
use common::{affine, metropolis};
use integration_content::metropolis::{self as content, village};
use integration_game::{
    city,
    landmarks::metropolis as game,
    walk::{CollisionWorld, WalkInput, Walker, WalkerSettings},
};

/// A sixtieth of a second, as the game steps.
const DT: f32 = 1.0 / 60.0;

/// Where a joint of a city structure stands: a lobby's leaves open or shut,
/// every other at its `initial`.
fn position(cooked: &CookedBuilding, index: usize, open: bool) -> f64 {
    let joint = &cooked.joints[index];
    let instance = cooked.instances[joint.instance as usize].id.as_str();
    if !instance.ends_with("/doors") {
        return joint.initial;
    }
    if !open {
        return 0.0;
    }
    let [low, high] = joint.kind.limits().expect("a door that opens has limits");
    if high.abs() >= low.abs() { high } else { low }
}

/// Everything the walker collides with, the lobby doors `open` or shut.
fn world(open: bool) -> CollisionWorld {
    let city = metropolis();
    let settings = WalkerSettings::default();
    let mut world = CollisionWorld::new();
    world.set_deck(Some(game::ROAD));
    world.set_deck_rise(game::RISE);
    let mut owner = 0;
    for chunk in &city.manifest.chunks {
        owner += 1;
        let streets = &city.files[&chunk.terrain_asset];
        world.add_cooked(
            owner,
            streets,
            affine(&Pose::at(chunk.terrain_translation), 1.0),
            |index| streets.joints[index].initial,
            settings.soft_sphere,
        );
        for placed in &chunk.structures {
            owner += 1;
            let cooked = &city.files[&placed.asset];
            world.add_cooked(
                owner,
                cooked,
                affine(&placed.pose(), placed.scale),
                |index| position(cooked, index, open),
                settings.soft_sphere,
            );
        }
    }
    world
}

/// The world with every lobby door open, and with every one shut.
fn worlds() -> &'static [CollisionWorld; 2] {
    static WORLDS: OnceLock<[CollisionWorld; 2]> = OnceLock::new();
    WORLDS.get_or_init(|| [world(true), world(false)])
}

fn flat(at: [f64; 2]) -> Vec2 {
    Vec2::new(at[0] as f32, at[1] as f32)
}

/// The yaw that faces a walker at `from` towards `to`: zero looks along −Z.
fn yaw_towards(from: Vec2, to: Vec2) -> f32 {
    let d = to - from;
    (-d.x).atan2(-d.y)
}

// --------------------------------------------------------------- landmarks

#[test]
fn the_game_and_the_content_agree_on_the_metropolis() {
    let close = |game: f32, content: f64, name: &str| {
        assert!(
            (f64::from(game) - content).abs() <= 1e-3,
            "{name}: the game has {game}, the content {content}"
        );
    };
    close(game::KERB, content::KERB, "KERB");
    close(game::PITCH, content::PITCH, "PITCH");
    close(game::BLOCK, content::BLOCK, "BLOCK");
    close(game::ROAD_WIDTH, content::ROAD, "ROAD");
    close(game::WALK_LINE, village::LINE, "LINE");
    close(game::SPAWN[0], content::SPAWN[0], "SPAWN");
    close(game::SPAWN[1], content::SPAWN[1], "SPAWN");
    let facing = Vec2::new(-game::SPAWN_YAW.sin(), -game::SPAWN_YAW.cos());
    assert!(facing.dot(flat(content::SPAWN_FACING).normalize()) > 0.999);
    // The spawn stands on the first block's pavement, between kerb and wall.
    let [x, z] = village::block_corner([0, 0]);
    assert!(content::SPAWN[0] > x && content::SPAWN[1] > z + 1.5);
    assert!(content::SPAWN[1] < z + content::SIDEWALK);
    // The game's crowd is laid on the district the content cooks.
    assert_eq!(content::BLOCKS, [3, 3]);
    // And every still stands inside the district's fence.
    let edge = 3.0 * game::PITCH + game::ROAD_WIDTH / 2.0;
    for (name, at, ..) in game::SHOTS {
        assert!(
            (-6.0..edge).contains(&at[0]) && (-6.0..edge).contains(&at[1]),
            "{name} stands at {at:?}"
        );
    }
}

/// Every light the game hangs on a kit part stands by what glows on that
/// part: within its glow's box grown by two metres, so a part that moves
/// its lamp head moves the game's number with a failing test.
#[test]
fn every_city_light_stands_by_what_glows() {
    let parts = ashlar_showcase::city::parts().expect("the kit");
    for (name, slot, offset, ..) in city::GLOWS {
        let matching: Vec<_> = parts
            .iter()
            .filter(|part| {
                if name.starts_with('-') {
                    city::lobby_width(&part.id).is_some()
                } else {
                    part.id == name
                }
            })
            .collect();
        assert!(!matching.is_empty(), "the kit has no {name}");
        for part in matching {
            let bounds = part
                .elements
                .iter()
                .filter(|element| element.material_slot == slot)
                .filter_map(|element| element.geometry.bounds())
                .reduce(|[a, b], [c, d]| [a.min(c), b.max(d)]);
            let [low, high] = bounds.unwrap_or_else(|| panic!("{} wears no {slot}", part.id));
            // A lobby's lights stand a share of its width along its glass.
            let x = if name.starts_with('-') {
                f64::from(offset[0]) * (high.x - low.x) + low.x
            } else {
                f64::from(offset[0])
            };
            let at = ashlar::glam::DVec3::new(x, f64::from(offset[1]), f64::from(offset[2]));
            let reach = ashlar::glam::DVec3::splat(2.0);
            assert!(
                at.cmpge(low - reach).all() && at.cmple(high + reach).all(),
                "{}: the light at {at} is not by its {slot}, {low} to {high}",
                part.id
            );
        }
    }
}

// ----------------------------------------------------------------- walking

/// A walker standing at `at`, settled, facing `towards`.
fn stand(world: &CollisionWorld, at: Vec2, towards: Vec2) -> Walker {
    let settings = WalkerSettings::default();
    let mut walker = Walker::new(
        Vec3::new(at.x, game::KERB + 0.3, at.y),
        yaw_towards(at, towards),
    );
    for _ in 0..60 {
        walker.step(world, WalkInput::default(), DT, &settings);
    }
    walker
}

/// Step `walker` towards `end` at a walk until it is within 0.3 m or
/// `seconds` pass. Answers whether it arrived.
fn walk_to(world: &CollisionWorld, walker: &mut Walker, end: Vec2, seconds: f32) -> bool {
    let settings = WalkerSettings::default();
    for _ in 0..(seconds / DT).ceil() as usize {
        let at = Vec2::new(walker.feet.x, walker.feet.z);
        if at.distance(end) < 0.3 {
            return true;
        }
        walker.yaw = yaw_towards(at, end);
        let input = WalkInput {
            forward: 1.0,
            right: 0.0,
            run: false,
        };
        walker.step(world, input, DT, &settings);
    }
    false
}

/// The walk from the spawn to the landmark: east along the first block's
/// pavement, over the crossing, north up the second block's pavement, over
/// the next crossing to the landmark's block, along its south pavement and
/// onto the forecourt before its door.
fn walk() -> Vec<Vec2> {
    let line = village::LINE;
    let corner = village::CORNER;
    let block = content::BLOCK;
    let [kx, kz] = village::block_corner([0, 0]);
    let [cx, cz] = village::block_corner([1, 0]);
    let [px, pz] = village::block_corner([1, 1]);
    [
        content::SPAWN,
        [kx + 12.0, kz + line],
        [kx + 39.8, kz + line],
        [kx + block - corner, kz + corner],
        [cx + corner, cz + corner],
        [cx + line, cz + 8.2],
        [cx + line, cz + 39.8],
        [cx + corner, cz + block - corner],
        [px + corner, pz + corner],
        [px + 8.2, pz + line],
        // Onto the forecourt short of the tram shelter, whose back stands
        // between the pavement and the door.
        [px + 12.0, pz + line],
        [px + block / 2.0, pz + 6.5],
    ]
    .map(flat)
    .to_vec()
}

#[test]
#[ignore = "cooks the metropolis; run in release with `just slice-check`"]
fn the_walker_goes_from_the_spawn_to_the_landmarks_door_and_in_when_it_is_open() {
    let [open, shut] = worlds();
    let legs = walk();
    let mut walker = stand(open, legs[0], legs[1]);
    assert!(
        (walker.feet.y - game::KERB).abs() < 0.08,
        "the spawn stands on the pavement: {}",
        walker.feet
    );
    let (mut lowest, mut highest) = (f32::MAX, f32::MIN);
    for end in &legs[1..] {
        let from = Vec2::new(walker.feet.x, walker.feet.z);
        let seconds = from.distance(*end) / WalkerSettings::default().walk_speed * 2.5 + 4.0;
        assert!(
            walk_to(open, &mut walker, *end, seconds),
            "the walker left {from} for {end} and stopped at {}, before {:?}",
            walker.feet,
            [0.1, 0.3, 0.9].map(|height| {
                let ahead = (*end - Vec2::new(walker.feet.x, walker.feet.z)).normalize_or_zero();
                open.cast_ray(
                    walker.feet + Vec3::Y * height,
                    Vec3::new(ahead.x, 0.0, ahead.y),
                    1.5,
                )
                .map(|hit| (hit.distance, hit.element))
            })
        );
        lowest = lowest.min(walker.feet.y);
        highest = highest.max(walker.feet.y);
    }
    // It never fell through a street and never climbed anything.
    assert!(lowest > game::ROAD - 0.05, "lowest {lowest}");
    // A dropped kerb's lip and a tree pit's edge are the most it stepped on.
    assert!(highest < game::KERB + 0.2, "highest {highest}");
    // The door: three metres inside it is the lobby. Shut, the leaves stop
    // the walker on the forecourt; open, it stands on the lobby's floor.
    let [px, pz] = village::block_corner([1, 1]);
    let door = flat([px + content::BLOCK / 2.0, pz + content::SIDEWALK + 8.0]);
    let inside = door + Vec2::new(0.0, 3.0);
    let forecourt = *legs.last().unwrap();
    let mut stopped = stand(shut, forecourt, inside);
    assert!(
        !walk_to(shut, &mut stopped, inside, 12.0),
        "a shut door let the walker in: {}",
        stopped.feet
    );
    assert!(stopped.feet.z < door.y + 0.4, "stopped at {}", stopped.feet);
    assert!(
        walk_to(open, &mut walker, inside, 12.0),
        "an open door kept the walker out: {}",
        walker.feet
    );
    assert!(
        walker.feet.y > game::KERB + 0.2 && walker.feet.y < game::ROAD + game::RISE,
        "the lobby's floor is a step up: {}",
        walker.feet
    );
}

/// A person's half width at the hips and shoulders, metres.
const HALF_WIDTH: f32 = 0.2;

/// Whether a person walking from `a` to `b` meets anything that stands
/// still: rays along the line at the hip and the chest, down its middle and
/// at either side. The shin is left out, since a kerb, a plinth and a
/// lobby's step are what the line goes over.
fn blocked(world: &CollisionWorld, a: Vec2, b: Vec2) -> Option<(f32, f32, String)> {
    let along = b - a;
    let length = along.length();
    if length < 1e-3 {
        return None;
    }
    let side = Vec2::new(-along.y, along.x) / length;
    for height in [0.9, 1.45] {
        for offset in [-HALF_WIDTH, 0.0, HALF_WIDTH] {
            let from = a + side * offset;
            let start = Vec3::new(from.x, game::KERB + height, from.y);
            let direction = Vec3::new(along.x, 0.0, along.y) / length;
            if let Some(hit) = world.cast_ray(start, direction, length) {
                let what = hit.element.map_or_else(
                    || "something".to_owned(),
                    |(instance, element)| format!("{instance}/{element}"),
                );
                return Some((height, hit.distance, what));
            }
        }
    }
    None
}

#[test]
#[ignore = "cooks the metropolis; run in release with `just slice-check`"]
fn the_citys_people_walk_no_way_through_a_wall_or_a_fitting() {
    let blocks = content::blocks().expect("the district");
    let village = village::village(&blocks, |_| [1.3, 2.8]).expect("the city's village");
    // Every lobby door open: people open them as they come.
    let world = &worlds()[0];
    let node = |n: u16| Vec2::from(village.nodes[usize::from(n)]);
    let mut faults = Vec::new();
    for [a, b] in &village.ways {
        if let Some((height, at, what)) = blocked(world, node(*a), node(*b)) {
            faults.push(format!(
                "the way {a}-{b} from {} to {} meets {what} {at:.2} m along at {height} m",
                node(*a),
                node(*b)
            ));
        }
    }
    for place in &village.places {
        for (k, spot) in place.spots.iter().enumerate() {
            let at = Vec2::from(spot.at);
            let by = node(spot.node.unwrap_or(place.node));
            if let Some((height, along, what)) = blocked(world, by, at) {
                faults.push(format!(
                    "{} spot {k}: the walk from {by} to {at} meets {what} {along:.2} m along at {height} m",
                    place.name
                ));
            }
            // And there is a floor under whoever stands there.
            if world.floor_near(at.x, at.y, game::KERB).is_none() {
                faults.push(format!("{} spot {k} at {at} stands on nothing", place.name));
            }
        }
    }
    assert!(
        faults.is_empty(),
        "{} faults:\n{}",
        faults.len(),
        faults.join("\n")
    );
}

/// Every pavement comes down a ramp to a lowered corner at each end. The
/// walker goes down each of the eight ramps of a block onto its corner: a
/// snap that took the walker back from the corner's edge once left it
/// standing a step short of five of them.
#[test]
#[ignore = "cooks the metropolis; run in release with `just slice-check`"]
fn the_walker_comes_down_every_ramp_onto_its_lowered_corner() {
    let [open, _] = worlds();
    let [x, z] = village::block_corner([1, 0]);
    let (near, far) = (village::CORNER, content::BLOCK - village::CORNER);
    for (from, end) in [
        ([8.5, near], [1.0, near]),
        ([39.5, near], [47.0, near]),
        ([far, 8.5], [far, 1.0]),
        ([far, 39.5], [far, 47.0]),
        ([39.5, far], [47.0, far]),
        ([8.5, far], [1.0, far]),
        ([near, 39.5], [near, 47.0]),
        ([near, 8.5], [near, 1.0]),
    ] {
        let (from, end) = (
            flat([x + from[0], z + from[1]]),
            flat([x + end[0], z + end[1]]),
        );
        let mut walker = stand(open, from, end);
        assert!(
            walk_to(open, &mut walker, end, 8.0),
            "the walker left {from} for {end} and stopped at {}",
            walker.feet
        );
        assert!(walker.feet.y < game::KERB - 0.1, "at {}", walker.feet);
    }
}
