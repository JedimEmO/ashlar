//! The template game's room fixtures over the cooked settlement: every pendant gets its light,
//! the fire and flame offsets sit on the catalogue's fire and flame, and every furnished room
//! and every window is lit.
//!
//! The houses are read as `slice_walk` reads them: the settlement `slice-stats` cooked under
//! `target/budgets/slice/assets` when it is there and has the houses, and one cooked under
//! `target/web-probe/slice-lights/assets` when it is not.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    reason = "a test over cooked files, where a failure is the test failing, in renderer \
              coordinates"
)]
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use ashlar::{
    CookedBuilding, Portal,
    furnish::{Catalogue, FurnishRoom, LAMP_DROP, RoomKind},
    glam::DVec3,
};
use ashlar_bevy::prelude::AshlarSpaces;
use ashlar_content::Content;
use ashlar_showcase::household::Household;
use bevy::math::Vec3;
use integration_content::CookOptions;
use integration_game::{
    fixtures::{CANDLE_FLAME, HEARTH_FIRE, RANGE_FIRE, fixtures},
    lights::FixtureKind,
};

fn target() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target"))
}

/// The structures the rooms are lit in: the four houses and the green's cottage.
const HOUSES: [&str; 5] = [
    "house-baker",
    "house-stone",
    "house-brick",
    "house-cottage",
    "green",
];

/// The cooked houses, by file stem, read once.
fn cooked() -> &'static BTreeMap<&'static str, CookedBuilding> {
    static COOKED: OnceLock<BTreeMap<&'static str, CookedBuilding>> = OnceLock::new();
    COOKED.get_or_init(|| {
        let shared = target().join("budgets/slice/assets");
        let manifest = Path::new(integration_content::WORLD_DIR).join("manifest.world.ron");
        let current = std::fs::read_to_string(shared.join(&manifest))
            .is_ok_and(|text| text.contains("house-baker"));
        let root = if current {
            shared
        } else {
            let own = target().join("web-probe/slice-lights/assets");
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
        HOUSES
            .into_iter()
            .map(|stem| {
                let path = root
                    .join(integration_content::WORLD_DIR)
                    .join("structures")
                    .join(format!("{stem}.ashlar"));
                let bytes =
                    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                (stem, CookedBuilding::read(&bytes).unwrap())
            })
            .collect()
    })
}

/// Risk R8 of the look pass: a merged house still lists its furniture's placements, so the
/// lights can be hung from them. House-baker has one pendant in every room, the stair core's
/// room on each storey too.
#[test]
fn the_cooked_house_keeps_its_pendants() {
    let baker = &cooked()["house-baker"];
    for room in &baker.rooms {
        let pendants = baker
            .instances
            .iter()
            .filter(|instance| instance.id.contains(&format!(":{}-pendant-", room.id)))
            .count();
        assert_eq!(pendants, 1, "{}", room.id);
    }
}

/// The rooms and portals of `cooked`, as the game's plugin gives them to a spawned building.
fn spaces(cooked: &CookedBuilding) -> AshlarSpaces {
    AshlarSpaces {
        rooms: cooked.rooms.clone(),
        portals: cooked
            .portals
            .iter()
            .map(|portal| Portal {
                id: portal.id.clone(),
                instance: portal.instance.clone(),
                element: portal.element.clone(),
                corners: portal.corners.map(DVec3::from_array),
                normal: DVec3::from_array(portal.normal),
                storey: portal.storey,
            })
            .collect(),
    }
}

/// Every cooked pendant lies in a room, and so has its light, and its bulb hangs
/// [`LAMP_DROP`] under that room's ceiling, the drop the lights' ranges and the floor-below cap
/// are worked out from. The light stands at the placement's origin by construction, so the
/// first part fails only for a pendant in no room.
#[test]
fn every_pendant_in_the_settlement_gets_its_light() {
    let mut count = 0;
    for (stem, cooked) in cooked() {
        let spaces = spaces(cooked);
        let found = fixtures(&cooked.instances, &spaces);
        for instance in cooked.instances.iter().filter(|i| i.id.contains("pendant")) {
            let bulb = instance.pose.translation.as_vec3();
            let light = found
                .iter()
                .find(|f| f.kind == FixtureKind::Pendant && f.at.distance(bulb) < 1e-3);
            let light =
                light.unwrap_or_else(|| panic!("{stem}: {} at {bulb} has no light", instance.id));
            let room = &spaces.rooms[light.room];
            let ceiling = (room.pose.translation.y + room.size[1]) as f32;
            let drop = ceiling - bulb.y;
            assert!(
                (drop - LAMP_DROP as f32).abs() < 0.05,
                "{stem}: {} hangs {drop} m under the ceiling of {}, not {LAMP_DROP}",
                instance.id,
                room.id
            );
            count += 1;
        }
    }
    assert!(count >= 30, "only {count} pendants in the settlement");
}

/// The middle of the bounds of `element` of the household part for `item`.
fn element_middle(item: &str, element: &str) -> Vec3 {
    let room = FurnishRoom {
        id: "s0-test".into(),
        kind: RoomKind::Living,
        group: Some("s0".into()),
        ring: vec![[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [0.0, 3.0]],
        floor: 0.0,
        height: 2.7,
        openings: Vec::new(),
    };
    let part = Household
        .part(item, &format!("test:{item}"), &room)
        .unwrap_or_else(|e| panic!("{item}: {}", e.reason));
    let [low, high] = part
        .elements
        .iter()
        .find(|e| e.id == element)
        .and_then(|e| e.geometry.bounds())
        .unwrap_or_else(|| panic!("{item} has no {element}"));
    ((low + high) * 0.5).as_vec3()
}

#[test]
fn the_fire_and_flame_offsets_match_the_catalogue() {
    for (item, element, offset) in [
        ("hearth", "embers", HEARTH_FIRE),
        ("range", "fire", RANGE_FIRE),
        ("candle-on-chest", "flame", CANDLE_FLAME),
    ] {
        let middle = element_middle(item, element);
        let offset = Vec3::from_array(offset);
        assert!(
            offset.distance(middle) < 0.35,
            "{item}: the light at {offset} is {} m from its {element} at {middle}",
            offset.distance(middle)
        );
    }
}

/// Whether a cooked portal is a window by its id: the generator's are `w-...`, the adobe
/// cottage's `window-...`.
fn is_window(portal: &Portal) -> bool {
    portal.id.starts_with("w-") || portal.id.contains("window")
}

#[test]
fn every_furnished_room_has_a_light() {
    for (stem, cooked) in cooked() {
        let spaces = spaces(cooked);
        let found = fixtures(&cooked.instances, &spaces);
        for (index, room) in spaces.rooms.iter().enumerate() {
            let lit = found.iter().any(|f| {
                f.room == index && matches!(f.kind, FixtureKind::Pendant | FixtureKind::Lamp)
            });
            assert!(lit, "{stem}: {} has no pendant or lamp", room.id);
        }
        let windows: Vec<&Portal> = spaces.portals.iter().filter(|p| is_window(p)).collect();
        assert!(!windows.is_empty(), "{stem} has no windows");
        for portal in windows {
            let centre = portal
                .corners
                .iter()
                .fold(DVec3::ZERO, |sum, corner| sum + *corner)
                .as_vec3()
                * 0.25;
            let near = found
                .iter()
                .filter(|f| f.kind == FixtureKind::Window)
                .any(|f| f.at.distance(centre) < 1.0);
            assert!(
                near,
                "{stem}: window {} at {centre} has no light",
                portal.id
            );
        }
        let lights: Vec<(FixtureKind, usize)> = [
            FixtureKind::Pendant,
            FixtureKind::Lamp,
            FixtureKind::Hearth,
            FixtureKind::Range,
            FixtureKind::Candle,
            FixtureKind::Window,
        ]
        .into_iter()
        .map(|kind| (kind, found.iter().filter(|f| f.kind == kind).count()))
        .collect();
        println!("{stem}: {} rooms, {lights:?}", spaces.rooms.len());
    }
}
