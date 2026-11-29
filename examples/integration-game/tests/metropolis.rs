//! The metropolis as a third place: the place switch and its paths, its
//! tour, the walker landing on a pavement with no ground under it, people's
//! footing on a road, a kerb and a lobby's floor, and the night between
//! towers.

use std::collections::HashSet;

use ashlar_bevy::prelude::MapCopy;
use bevy::prelude::*;
use integration_game::{
    capture, city,
    colliders::landing,
    landmarks::metropolis,
    place::Place,
    walk::{CollisionWorld, Shape},
};

#[test]
fn the_metropolis_is_named_and_its_files_are_its_own() {
    assert_eq!(Place::parse("metropolis"), Some(Place::Metropolis));
    assert_eq!(
        Place::parse(Place::Metropolis.name()),
        Some(Place::Metropolis)
    );
    assert_eq!(
        Place::Metropolis.manifest(),
        "metropolis/world/manifest.world.ron"
    );
    assert_eq!(
        Place::Metropolis.library(MapCopy::Raw),
        "metropolis/materials/library.materials.ron"
    );
    assert_eq!(
        Place::Metropolis.library(MapCopy::BlockCompressed),
        "metropolis/materials-bc/library.materials.ron"
    );
    assert_eq!(
        Place::Metropolis.library(MapCopy::Astc),
        "metropolis/materials-astc/library.materials.ron"
    );
    let (at, yaw, deck) = Place::Metropolis.spawn();
    assert_eq!(at, metropolis::SPAWN);
    assert!((yaw - metropolis::SPAWN_YAW).abs() < 1e-6);
    // The walker lands on the pavement, a kerb over the carriageways.
    assert_eq!(deck, Some(metropolis::KERB));
    assert_eq!(Place::Metropolis.title(), "ashlar — the metropolis");
    let files = integration_game::people::Files::of(Place::Metropolis);
    assert_eq!(files.village, "metropolis/people/metropolis.village.ron");
    assert_eq!(
        files.recipe("clerk", false),
        "metropolis/people/clerk.person"
    );
    assert_eq!(
        files.recipe("clerk", true),
        "metropolis/people-bc/clerk.person"
    );
}

#[test]
fn the_metropolis_tour_is_named_for_it_and_stands_on_its_pavements() {
    let tour = Place::Metropolis.tour();
    assert_eq!(tour.len(), metropolis::SHOTS.len());
    let mut names = HashSet::new();
    for shot in &tour {
        assert!(shot.name.starts_with("metropolis-"), "{}", shot.name);
        assert!(names.insert(shot.name.clone()), "{} twice", shot.name);
        assert_eq!(shot.height, Some(metropolis::KERB), "{}", shot.name);
        assert_eq!(capture::Shot::named(&shot.name).as_ref(), Some(shot));
    }
    // It is met at night in the rain, and has a dry night and a day in it.
    assert!(tour[0].storm && (tour[0].hour - metropolis::HOUR).abs() < 1e-6);
    assert!(tour.iter().any(|shot| !shot.storm && shot.hour > 20.0));
    assert!(tour.iter().any(|shot| (8.0..17.0).contains(&shot.hour)));
    // The first looks east along the pavement, the way the spawn faces.
    let forward = Quat::from_rotation_y(tour[0].yaw) * Vec3::NEG_Z;
    assert!(forward.x > 0.9, "{forward}");
    // And neither of the other places' tours has gained a shot of it.
    for place in [Place::Settlement, Place::Station] {
        assert!(
            place
                .tour()
                .iter()
                .all(|shot| !shot.name.starts_with("metropolis-"))
        );
    }
}

/// A slab from `low` to `high`, as a cooked proxy's corners.
fn slab(low: Vec3, high: Vec3) -> Shape {
    let corners: Vec<Vec3> = (0..8)
        .map(|k| {
            Vec3::new(
                if k & 1 == 0 { low.x } else { high.x },
                if k & 2 == 0 { low.y } else { high.y },
                if k & 4 == 0 { low.z } else { high.z },
            )
        })
        .collect();
    Shape::Points(corners.into())
}

/// A carriageway at 0, a pavement a kerb over it and a lobby's floor a step
/// over that, side by side along `x`.
fn street() -> CollisionWorld {
    let mut world = CollisionWorld::new();
    world.set_deck(Some(metropolis::ROAD));
    world.set_deck_rise(metropolis::RISE);
    world.add(
        1,
        slab(Vec3::new(-6.0, -0.3, -6.0), Vec3::new(0.0, 0.0, 6.0)),
    );
    world.add(
        2,
        slab(
            Vec3::new(0.0, -0.3, -6.0),
            Vec3::new(3.0, metropolis::KERB, 6.0),
        ),
    );
    world.add(
        3,
        slab(
            Vec3::new(3.0, -0.3, -6.0),
            Vec3::new(9.0, metropolis::KERB + 0.32, 6.0),
        ),
    );
    world
}

#[test]
fn feet_land_on_a_pavement_and_wait_where_nothing_has_come_in() {
    let world = street();
    let on = |x: f32| landing(&world, Vec3::new(x, 2.0, 0.0), 0.5, Some(metropolis::KERB));
    assert_eq!(on(1.5), Some(metropolis::KERB));
    // Past the last slab nothing is under the feet yet.
    assert_eq!(on(20.0), None);
}

#[test]
fn people_stand_on_the_road_the_kerb_and_a_lobbys_floor() {
    use ashlar_people_life_bevy::{Footing, life::ActivityId};
    let world = integration_game::colliders::Collisions(street());
    let idle = ActivityId::idle();
    let height = |x: f32| world.height(Vec2::new(x, 0.0), &idle);
    assert!(height(-3.0).is_some_and(|y| y.abs() < 1e-3));
    assert!(height(1.5).is_some_and(|y| (y - metropolis::KERB).abs() < 1e-3));
    assert!(height(6.0).is_some_and(|y| (y - metropolis::KERB - 0.32).abs() < 1e-3));
    // Where nothing has come in, nobody is stood in the air.
    assert_eq!(height(20.0), None);
    // A station's deck is one level: its people do not climb a kerb's height.
    let mut flat = street();
    flat.set_deck_rise(0.0);
    let flat = integration_game::colliders::Collisions(flat);
    assert!(
        flat.height(Vec2::new(1.5, 0.0), &idle)
            .is_some_and(|y| y.abs() < 1e-3)
    );
}

#[test]
fn the_night_between_towers_keeps_a_share_of_the_sky_and_the_day_all_of_it() {
    let share = city::SkyShare(0.3);
    assert!((share.mist_at(0.9) - 1.0).abs() < 1e-6);
    assert!((share.mist_at(-0.5) - city::MIST_SHARE).abs() < 1e-6);
    assert!((share.at(0.9) - 1.0).abs() < 1e-6);
    assert!((share.at(0.06) - 1.0).abs() < 1e-6);
    assert!((share.at(-0.5) - 0.3).abs() < 1e-6);
    let dusk = share.at(-0.02);
    assert!(dusk > 0.3 && dusk < 1.0, "{dusk}");
}
