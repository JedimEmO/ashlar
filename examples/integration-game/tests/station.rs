//! The station as a second place: the place switch and its paths, the
//! station's tour, its fixtures read from instance ids, the walker landing
//! on a deck with no ground under it, and the settlement's tour left as it
//! was.

use std::collections::HashSet;

use ashlar_bevy::{
    ashlar::{CookedInstance, Pose, Room},
    prelude::{AshlarSpaces, MapCopy},
};
use bevy::prelude::*;
use integration_game::{
    capture,
    colliders::{Player, landing},
    fixtures::{LAMP_LENS, LAMP_TIP, STRIP_TIP, fixtures},
    landmarks,
    lights::{FixtureKind, LampLook},
    place::Place,
    walk::{CollisionWorld, Shape},
};

#[test]
fn a_place_is_named_and_its_files_are_its_own() {
    assert_eq!(Place::parse("settlement"), Some(Place::Settlement));
    assert_eq!(Place::parse("station"), Some(Place::Station));
    assert_eq!(Place::parse("moon"), None);
    for place in [Place::Settlement, Place::Station] {
        assert_eq!(Place::parse(place.name()), Some(place));
    }
    assert_eq!(Place::default(), Place::Settlement);
    assert_eq!(Place::Settlement.manifest(), integration_game::MANIFEST);
    assert_eq!(
        Place::Station.manifest(),
        "station/world/manifest.world.ron"
    );
    for copy in [MapCopy::Raw, MapCopy::BlockCompressed, MapCopy::Astc] {
        assert_eq!(
            Place::Settlement.library(copy),
            integration_game::library(copy)
        );
    }
    assert_eq!(
        Place::Station.library(MapCopy::Raw),
        "station/materials/library.materials.ron"
    );
    assert_eq!(
        Place::Station.library(MapCopy::BlockCompressed),
        "station/materials-bc/library.materials.ron"
    );
    assert_eq!(
        Place::Station.library(MapCopy::Astc),
        "station/materials-astc/library.materials.ron"
    );
    let (at, yaw, deck) = Place::Station.spawn();
    assert_eq!(at, landmarks::station::SPAWN);
    assert!((yaw - landmarks::station::SPAWN_YAW).abs() < 1e-6);
    assert_eq!(deck, Some(landmarks::station::DECK));
    assert_eq!(Place::Settlement.spawn().2, None);
    assert_eq!(Place::Station.title(), "ashlar — the station");
    // Built here with no `ASHLAR_PLACE`, as the gate builds it.
    if option_env!("ASHLAR_PLACE").is_none() {
        assert_eq!(Place::from_build(), Place::Settlement);
    }
}

#[test]
fn the_station_tour_is_named_for_the_station_and_stands_on_its_deck() {
    let tour = Place::Station.tour();
    // The stills of the rooms, then the stills with the crew in them, then
    // the stills from outside.
    assert_eq!(
        tour.len(),
        landmarks::station::SHOTS.len()
            + landmarks::station::CREW_SHOTS.len()
            + landmarks::station::OUTSIDE_SHOTS.len()
    );
    let inside = landmarks::station::SHOTS.len() + landmarks::station::CREW_SHOTS.len();
    for (k, shot) in tour.iter().enumerate() {
        assert_eq!(shot.eye.is_some(), k >= inside, "{}", shot.name);
    }
    let mut names = HashSet::new();
    for shot in &tour {
        assert!(
            shot.name.starts_with("station-"),
            "{} is not a station shot",
            shot.name
        );
        assert!(names.insert(shot.name.clone()), "{} twice", shot.name);
        assert_eq!(shot.height, Some(landmarks::station::DECK), "{}", shot.name);
    }
    // The wave one stills, in order, first.
    let first: Vec<&str> = tour.iter().take(8).map(|shot| shot.name.as_str()).collect();
    assert_eq!(
        first,
        [
            "station-corridor",
            "station-bulkhead",
            "station-bulkhead-open",
            "station-cabin",
            "station-viewport",
            "station-cabin-desk",
            "station-corridor-night",
            "station-cabin-night",
        ]
    );
    // A shot yaws from where it stands towards what it looks at: the
    // corridor's looks east, along `+X`.
    let corridor = &tour[0];
    let forward = Quat::from_rotation_y(corridor.yaw) * Vec3::NEG_Z;
    assert!(forward.x > 0.99, "{forward}");
    assert_eq!(corridor.hour, 10.0);
    assert_eq!(tour[6].hour, 23.0);
    assert_eq!(tour[1].doors, Some(capture::Doors::Shut));
    assert_eq!(tour[2].doors, Some(capture::Doors::Open));
    assert_eq!(corridor.doors, None);
    // And every station shot can be named on its own.
    for shot in &tour {
        assert_eq!(capture::Shot::named(&shot.name).as_ref(), Some(shot));
    }
}

/// Every shot of the settlement's tour, by name, as it stood before the
/// station came: the station adds none to it and moves none.
const SETTLEMENT_SHOTS: [&str; 72] = [
    "spawn",
    "green",
    "cottage-door",
    "cottage-inside",
    "bridge",
    "keep-gate",
    "far-view",
    "night",
    "storm",
    "houses-street",
    "baker-door",
    "baker-window-out",
    "baker-window-in-day",
    "baker-window-in-night",
    "stone-window-out",
    "stone-window-in-day",
    "stone-window-in-night",
    "cottage-window-out",
    "cottage-window-in-day",
    "cottage-window-in-night",
    "brick-window-out",
    "brick-window-in-day",
    "brick-window-in-night",
    "stone-kitchen",
    "stone-bedroom",
    "stone-bath",
    "stone-store",
    "cottage-living",
    "brick-stair",
    "brick-study",
    "baker-bath",
    "adobe-inside",
    "adobe-in-night",
    "stone-bed",
    "brick-desk",
    "baker-table",
    "stone-bedroom-night",
    "village-night",
    "handover-58",
    "handover-62",
    "handover-58-day",
    "handover-62-day",
    "stone-kitchen-night",
    "cottage-living-night",
    "sun-patch",
    "hearth-night",
    "brick-stair-night",
    "beam",
    "motes",
    "hearth-fire",
    "candle",
    "chimney",
    "chimney-storm",
    "focus-near",
    "focus-far",
    "exposure-window",
    "exposure-doorway",
    "overcast",
    "rooms-together-night",
    "keep-yard-over",
    "baker-back",
    "between-houses",
    "keep-inside",
    "cottage-parlour",
    "stone-yard",
    "cottage-garden",
    "green-common",
    "stone-store-full",
    "keep-armoury",
    "people-green",
    "people-road",
    "people-street",
];

#[test]
fn the_settlements_tour_is_as_it_was() {
    let names: Vec<String> = capture::tour().into_iter().map(|shot| shot.name).collect();
    assert_eq!(names, SETTLEMENT_SHOTS);
    assert_eq!(Place::Settlement.tour(), capture::tour());
    assert!(names.iter().all(|name| !name.starts_with("station-")));
}

/// A placement of the part called `id` at `at`, facing `+Z`.
fn placed(id: &str, at: [f64; 3]) -> CookedInstance {
    CookedInstance {
        id: id.into(),
        part: id.into(),
        pose: Pose::at(at),
        storey: None,
        palette: 0,
        replaces: Vec::new(),
        shadow: false,
    }
}

#[test]
fn a_station_fixture_is_known_by_its_id() {
    let corridor = Room::new("corridor", [14.0, 2.8, 2.4]);
    let spaces = AshlarSpaces {
        rooms: vec![corridor],
        ..AshlarSpaces::default()
    };
    let lights = fixtures(
        &[
            placed("light-strip-corridor-1", [2.4, 2.7, 0.3]),
            placed("light-panel-corridor-1", [7.2, 2.75, 1.2]),
            placed("light-glow-corridor-1", [5.0, 1.2, 0.1]),
            placed("light-guide-corridor-1", [9.0, 0.05, 0.2]),
            // A thing stood on a strip's housing is not the strip.
            placed("light-strip-corridor-1/top/rule#0", [2.4, 2.6, 0.3]),
            // Outside every room: no light.
            placed("light-strip-corridor-9", [30.0, 2.7, 0.3]),
        ],
        &spaces,
    );
    let kinds: Vec<FixtureKind> = lights.iter().map(|light| light.kind).collect();
    assert_eq!(
        kinds,
        [
            FixtureKind::Strip,
            FixtureKind::Panel,
            FixtureKind::Glow,
            FixtureKind::Guide
        ],
        "{lights:?}"
    );
    let strip = lights[0];
    // Down, and tipped across the corridor towards its centre line.
    let tip = strip.aim.angle_between(Vec3::NEG_Y);
    assert!((tip - STRIP_TIP).abs() < 1e-4, "{tip}");
    assert!(strip.aim.z > 0.0 && strip.aim.x.abs() < 1e-5, "{strip:?}");
    assert_eq!(lights[1].aim, Vec3::NEG_Y);
    assert!((lights[2].aim - Vec3::Z).length() < 1e-5, "{:?}", lights[2]);
    assert!(lights[2].at.z > 0.1, "a glow stands out of its face");
    assert!(
        lights.iter().all(|light| light.room == 0),
        "every light is the corridor's"
    );
    // The corridor has strips, so it gets no lamp of its own.
    assert!(!kinds.contains(&FixtureKind::Lamp));
}

#[test]
fn a_cabin_reading_lamp_is_a_warm_lamp_and_an_end_wall_strip_tips_into_the_room() {
    // A cabin 3.6 m across and 4 m deep: its centre line runs along Z.
    let cabin = Room::new("cabin", [3.6, 2.8, 4.0]);
    let spaces = AshlarSpaces {
        rooms: vec![cabin],
        ..AshlarSpaces::default()
    };
    let lights = fixtures(
        &[
            // On the far wall, on the centre line.
            placed("light-strip-cabin-1", [1.8, 2.45, 3.95]),
            // On the near wall, facing into the room along +Z.
            placed("light-lamp-cabin-1", [1.0, 1.3, 0.0]),
        ],
        &spaces,
    );
    let kinds: Vec<FixtureKind> = lights.iter().map(|light| light.kind).collect();
    assert_eq!(kinds, [FixtureKind::Strip, FixtureKind::Lamp], "{lights:?}");
    let strip = lights[0];
    let tip = strip.aim.angle_between(Vec3::NEG_Y);
    assert!((tip - STRIP_TIP).abs() < 1e-4, "{tip}");
    assert!(strip.aim.z < 0.0 && strip.aim.x.abs() < 1e-5, "{strip:?}");
    let lamp = lights[1];
    let under = Vec3::new(1.0, 1.3, 0.0) + Vec3::from_array(LAMP_LENS);
    assert!(lamp.at.distance(under) < 1e-5, "{lamp:?}");
    let down = lamp.aim.angle_between(Vec3::Z);
    assert!(
        (down - LAMP_TIP).abs() < 1e-4 && lamp.aim.y < 0.0,
        "{lamp:?}"
    );
    // In the station a lamp is the warm accent, and in the settlement the
    // lamp it always was.
    for look in [LampLook::PLAIN, LampLook::SOFT, LampLook::HEAVY] {
        let accent = look.of_in(FixtureKind::Lamp, Place::Station);
        assert_eq!(accent, &look.accent);
        assert!(
            accent.colour[0][2] < 0.5 * accent.colour[0][0],
            "{accent:?}"
        );
        assert_eq!(look.of_in(FixtureKind::Lamp, Place::Settlement), &look.lamp);
    }
}

#[test]
fn the_station_darkens_from_plain_to_heavy_and_on_the_night_shift() {
    let looks = [LampLook::PLAIN, LampLook::SOFT, LampLook::HEAVY];
    for pair in looks.windows(2) {
        assert!(pair[0].station_ev[0] > pair[1].station_ev[0]);
        assert!(pair[0].station_bounce[0] > pair[1].station_bounce[0]);
    }
    for look in looks {
        // By night the strips fall further than the eye opens.
        let [day, night] = look.strip.lumens;
        let opened = 2f32.powf(look.station_ev[1] - look.station_ev[0]);
        assert!(night * opened < 0.5 * day, "{look:?}");
        assert!(look.station_bounce[1] < 0.5 * look.station_bounce[0]);
        assert!(look.guide.lumens[0] == 0.0 && look.guide.lumens[1] > 0.0);
        // Cool by day, amber by night.
        assert!(look.strip.colour[0][2] > look.strip.colour[0][0]);
        assert!(look.strip.colour[1][2] < 0.5 * look.strip.colour[1][0]);
    }
    // The lens follows its strip: as authored by day, the night's amber by
    // night.
    let lens = [7.4, 8.6, 10.0];
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
    assert!(near(integration_game::space::lens_glow(lens, 0.0), lens));
    assert!(near(
        integration_game::space::lens_glow(lens, 1.0),
        integration_game::space::NIGHT_LENS
    ));
}

#[test]
fn feet_land_on_a_deck_with_no_ground_under_it() {
    let mut world = CollisionWorld::new();
    let corners: Vec<Vec3> = [-0.3_f32, 0.0]
        .iter()
        .flat_map(|&y| {
            [[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]].map(|[x, z]| Vec3::new(x, y, z))
        })
        .collect();
    world.add(1, Shape::Points(corners.into()));
    let feet = Vec3::new(0.5, 0.0, 0.5);
    assert_eq!(world.ground_at(feet.x, feet.z), None, "no height field");
    assert_eq!(landing(&world, feet, 0.5, Some(0.0)), Some(0.0));
    // Without a deck the feet wait for ground, as on the settlement.
    assert_eq!(landing(&world, feet, 0.5, None), None);
    // Off the box there is nothing to stand on.
    assert_eq!(
        landing(&world, Vec3::new(5.0, 0.0, 5.0), 0.5, Some(0.0)),
        None
    );
    // A deck far over the box is not the box's.
    assert_eq!(landing(&world, feet, 0.5, Some(3.0)), None);
    let player = Player::on_deck([0.5, 0.5], 0.0, 0.0);
    assert_eq!(player.land_at, Some(0.0));
    assert!(player.landing.is_some());
}
