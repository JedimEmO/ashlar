//! The metropolis's lights: what its lamps, signs and shopfronts throw on
//! the street by night.
//!
//! An emissive surface adds to the colour it is seen in and lights nothing
//! else. That is right for a lit window forty storeys up and wrong for a
//! sodium lamp over wet paving, so every kit part that glows near the ground
//! gets a light: a street lamp a spot under its head, a caged lamp, a blade
//! sign, a stall and a holo screen a point light where they glow, and a
//! lobby's shopfront two lights before its glass. [`GLOWS`] says which parts,
//! where in each part's frame, and how strongly. The colour is read from the
//! cooked file: the material the placement's slot is bound to ([`colour`]),
//! so a magenta sign washes its wall magenta.
//!
//! The lights are hung once for each block drawn whole, as children of its
//! root, and the [`BUDGET`] nearest the camera within [`REACH`] burn. None of
//! them casts a shadow. By day they are all off.
use ashlar_bevy::{
    ashlar::CookedBuilding,
    prelude::{AshlarBuilding, AshlarSpawnBeyond, BakedBuildingAsset},
};
use bevy::prelude::*;

use crate::{SliceCamera, lights::night, sky::DayCycle};

/// How a glow lights the street.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Throw {
    /// A spot straight down, with this outer angle, radians.
    Down(f32),
    /// Every way.
    Round,
}

/// One glowing kit part: the part's id, or what its id ends in when that
/// starts with `-`; the slot that glows; where the light stands in the
/// part's frame; how it throws; its lumens by night; and its reach, metres.
pub type Glow = (&'static str, &'static str, [f32; 3], Throw, f32, f32);

/// The kit parts that light the street. Each offset is the middle of what
/// glows, moved a hand or more clear of the part, so the light does not
/// stand inside its own cage; `integration-content`'s `metropolis` test holds each to the
/// part's geometry.
pub const GLOWS: [Glow; 14] = [
    (
        "city:lamp",
        "lamp",
        [0.0, 6.3, -1.85],
        Throw::Down(0.6),
        7_000_000.0,
        17.0,
    ),
    (
        "city:wall-lamp",
        "lamp",
        [0.0, -0.35, -0.6],
        Throw::Round,
        450_000.0,
        9.0,
    ),
    (
        "city:blade-sign",
        "neon",
        [0.0, 1.5, -1.25],
        Throw::Round,
        300_000.0,
        8.0,
    ),
    (
        "city:facade-sign",
        "holo",
        [0.0, 5.0, -0.8],
        Throw::Round,
        800_000.0,
        14.0,
    ),
    (
        "city:billboard",
        "holo",
        [0.0, 6.8, -1.2],
        Throw::Round,
        1_200_000.0,
        18.0,
    ),
    (
        "city:stall",
        "neon",
        [0.0, 1.9, -1.0],
        Throw::Round,
        250_000.0,
        6.0,
    ),
    (
        "city:noodle-bar",
        "neon",
        [0.0, 1.9, -1.0],
        Throw::Round,
        250_000.0,
        6.0,
    ),
    (
        "city:vending",
        "holo",
        [0.0, 1.15, -0.8],
        Throw::Round,
        150_000.0,
        5.0,
    ),
    (
        "city:newsstand",
        "holo",
        [0.0, 1.1, -0.8],
        Throw::Round,
        120_000.0,
        5.0,
    ),
    (
        "city:holo-pillar",
        "neon",
        [0.0, 4.4, -1.6],
        Throw::Round,
        1_000_000.0,
        16.0,
    ),
    (
        "city:tram-stop",
        "light",
        [0.0, 2.0, -1.0],
        Throw::Down(1.2),
        900_000.0,
        7.0,
    ),
    (
        "city:cable-6",
        "neon",
        [3.0, -1.2, 0.0],
        Throw::Round,
        200_000.0,
        7.0,
    ),
    (
        "city:cable-10",
        "neon",
        [5.0, -1.4, 0.0],
        Throw::Round,
        220_000.0,
        8.0,
    ),
    (
        "-lobby",
        "shop",
        [0.25, 2.7, -1.6],
        Throw::Round,
        500_000.0,
        11.0,
    ),
];

/// How big a street lamp's and any other city light's source is taken to
/// be, metres: small, so its highlight on wet paving is a point that
/// stretches toward the eye and not a dull patch.
pub const SOURCE: [f32; 2] = [0.2, 0.12];

/// The highest a room's floor may stand over its block's ground, metres, for
/// its fixtures to be hung as lights: the ground floors, which are the rooms
/// a walker reaches.
pub const WALKED_FLOOR: f32 = 2.0;

/// How far over [`WALKED_FLOOR`] a portal's top may stand to belong to a
/// walked room, metres: a double-height lobby's glass.
pub const WALKED_GLASS: f32 = 8.0;

/// The rooms of a block a walker reaches, and the portals at their height.
/// A block declares a room on every storey of every tower, eight thousand of
/// them, and working out the fixtures of them all as the block came in held
/// a browser's frame for half a second.
#[must_use]
pub fn walked(spaces: &ashlar_bevy::prelude::AshlarSpaces) -> ashlar_bevy::prelude::AshlarSpaces {
    #[expect(clippy::cast_possible_truncation, reason = "a height in metres")]
    let low = |y: f64| y as f32;
    ashlar_bevy::prelude::AshlarSpaces {
        rooms: spaces
            .rooms
            .iter()
            .filter(|room| low(room.pose.translation.y) <= WALKED_FLOOR)
            .cloned()
            .collect(),
        portals: spaces
            .portals
            .iter()
            .filter(|portal| {
                portal
                    .corners
                    .iter()
                    .all(|corner| low(corner.y) <= WALKED_FLOOR + WALKED_GLASS)
            })
            .cloned()
            .collect(),
    }
}

/// The most city lights burning at once.
pub const BUDGET: usize = 72;
/// The most on the handheld tier.
pub const HANDHELD_BUDGET: usize = 24;
/// How far from the camera a city light may burn, metres.
pub const REACH: f32 = 85.0;

/// The colour of the light a surface wearing material `key` throws, linear
/// and at most one in its brightest channel: the kit's neons and holo
/// screens by name, sodium for a lamp, a warm white for a shopfront and a
/// cool one for anything else that glows.
#[must_use]
pub fn colour(key: &str) -> [f32; 3] {
    const TABLE: [(&str, [f32; 3]); 9] = [
        ("neon-magenta", [1.0, 0.06, 0.62]),
        ("neon-cyan", [0.05, 0.75, 1.0]),
        ("neon-amber", [1.0, 0.4, 0.05]),
        ("neon-green", [0.12, 1.0, 0.25]),
        ("holo-magenta", [1.0, 0.2, 0.7]),
        ("holo-cyan", [0.2, 0.8, 1.0]),
        ("holo-sign", [0.3, 0.85, 1.0]),
        ("sodium", [1.0, 0.56, 0.2]),
        ("shopfront", [1.0, 0.82, 0.6]),
    ];
    TABLE
        .iter()
        .find(|(name, _)| key.contains(name))
        .map_or([0.8, 0.9, 1.0], |(_, colour)| *colour)
}

/// The share of the moon's and the night sky's light that reaches a street
/// between towers. The settlement's night is moonlit, which is right for a
/// valley; the same light on a carriageway forty storeys down reads as a
/// flat grey day, and the lamps' pools are lost in it. By day the share is
/// one. The look's sky light is multiplied by it.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct SkyShare(pub f32);

impl SkyShare {
    /// The share with the sun at `sun_elevation`, radians: one by day,
    /// `self.0` once the sun is 0.1 rad under the horizon.
    #[must_use]
    pub fn at(self, sun_elevation: f32) -> f32 {
        let night = ((0.05 - sun_elevation) / 0.15).clamp(0.0, 1.0);
        1.0 + (self.0 - 1.0) * night
    }

    /// What the storm's mist keeps of its density with the sun at
    /// `sun_elevation`: all of it by day, [`MIST_SHARE`] by night.
    #[must_use]
    pub fn mist_at(self, sun_elevation: f32) -> f32 {
        let night = ((0.05 - sun_elevation) / 0.15).clamp(0.0, 1.0);
        1.0 + (MIST_SHARE - 1.0) * night
    }
}

/// What the mist keeps of its density at night in the city.
pub const MIST_SHARE: f32 = 0.1;
/// How many stops darker than the settlement the city's night is exposed
/// out of doors.
pub const NIGHT_STOPS: f32 = 1.0;

/// A light of the city, a child of its block's root.
#[derive(Component, Clone, Copy, Debug)]
pub struct CityLight {
    /// Its lumens by night.
    pub lumens: f32,
}

/// On a block's root whose lights are hung.
#[derive(Component, Clone, Copy, Debug)]
pub struct CityLightsHung;

/// One light to hang: where, in the building's frame, its colour, how it
/// throws, its lumens and its reach.
pub type Hung = (Vec3, [f32; 3], Throw, f32, f32);

/// The width of the lobby a part is, from its name: 18 for
/// `city:tower-18x16-lobby`. `None` for a part that is no lobby, as
/// `city:pipes-lobby`, the pipes up a lobby's side wall.
#[must_use]
pub fn lobby_width(part: &str) -> Option<f32> {
    let plan = part.strip_suffix("-lobby")?.rsplit('-').next()?;
    let (width, depth) = plan.split_once('x')?;
    depth.parse::<f32>().ok()?;
    width.parse().ok()
}

/// The lights of `cooked`'s placements, by [`GLOWS`].
#[must_use]
pub fn glows(cooked: &CookedBuilding) -> Vec<Hung> {
    let mut out = Vec::new();
    for instance in &cooked.instances {
        let Some(&(name, slot, offset, throw, lumens, range)) = GLOWS.iter().find(|(name, ..)| {
            name.strip_prefix('-')
                .map_or(instance.part == *name, |end| {
                    instance.part.ends_with(&format!("-{end}"))
                })
        }) else {
            continue;
        };
        let key = cooked
            .palettes
            .get(instance.palette as usize)
            .and_then(|palette| palette.iter().find(|(name, _)| name == slot))
            .and_then(|(_, binding)| cooked.bindings.get(*binding as usize))
            .map_or("", |binding| binding.material.as_str());
        let mut at = |offset: [f32; 3]| {
            let point = instance
                .pose
                .transform_point(Vec3::from_array(offset).as_dvec3())
                .as_vec3();
            out.push((point, colour(key), throw, lumens, range));
        };
        if name.starts_with('-') {
            // A lobby's glass runs the width of its front: a light at each
            // quarter of it, before the glass.
            let Some(width) = lobby_width(&instance.part) else {
                continue;
            };
            for share in [offset[0], 1.0 - offset[0]] {
                at([width * share, offset[1], offset[2]]);
            }
        } else {
            at(offset);
        }
    }
    out
}

/// How many people more than its residents the metropolis has on its
/// streets when nothing says otherwise: [`crate::crowd::Crowd`], which
/// `--crowd N` changes.
pub const CROWD: usize = 40;

/// Where the metropolis's crowd's `index`th person is put: a walker on a
/// pavement for an even index, to and fro along one side of a block on the
/// line the residents walk; a stander for an odd one, in the market's lanes,
/// on the landmark's forecourt and then at the blocks' corners, two by two
/// and turned to each other. Neither depends on how many there are.
#[must_use]
pub fn crowd_place(index: usize) -> crate::crowd::Extra {
    use crate::landmarks::metropolis::{BLOCK, PITCH, ROAD_WIDTH, WALK_LINE};
    const STANDING: [&str; 6] = [
        "talk",
        "listen",
        "look",
        "arms-crossed",
        "idle",
        "hands-on-hips",
    ];
    #[allow(
        clippy::cast_precision_loss,
        reason = "an index of a few hundred people"
    )]
    let n = index as f32;
    let corner = |block: usize| {
        #[allow(clippy::cast_precision_loss, reason = "one of nine blocks")]
        let (i, j) = ((block % 3) as f32, (block / 3) as f32);
        Vec2::new(i * PITCH + ROAD_WIDTH / 2.0, j * PITCH + ROAD_WIDTH / 2.0)
    };
    let slot = index / 2;
    if index.is_multiple_of(2) {
        // Thirty-six sides, taken seven apart so the first few are spread
        // over the district.
        let side = (slot * 7) % 36;
        let origin = corner(side / 4);
        let (from, to) = (8.2, BLOCK - 8.2);
        let (a, b) = match side % 4 {
            0 => (Vec2::new(from, WALK_LINE), Vec2::new(to, WALK_LINE)),
            1 => (
                Vec2::new(BLOCK - WALK_LINE, from),
                Vec2::new(BLOCK - WALK_LINE, to),
            ),
            2 => (
                Vec2::new(to, BLOCK - WALK_LINE),
                Vec2::new(from, BLOCK - WALK_LINE),
            ),
            _ => (Vec2::new(WALK_LINE, to), Vec2::new(WALK_LINE, from)),
        };
        return crate::crowd::Extra {
            from: origin + a,
            to: Some(origin + b),
            offset: (n * 5.3) % (2.0 * (to - from)),
            clip: "idle",
            facing: None,
        };
    }
    // Pairs: the market's two lanes, the forecourt, then the corners.
    let pair = slot / 2;
    let first = slot.is_multiple_of(2);
    #[allow(clippy::cast_precision_loss, reason = "a few dozen pairs")]
    let (middle, apart) = match pair {
        0..=7 => {
            let market = corner(3);
            // Between the two lanes, clear of the pillar and the benches.
            let lane = if pair.is_multiple_of(2) { -1.6 } else { 1.6 };
            (
                market + Vec2::new([11.0, 17.5, 30.5, 37.0][pair / 2], BLOCK / 2.0 + lane),
                Vec2::new(0.55, 0.0),
            )
        }
        8..=11 => {
            let landmark = corner(4);
            (
                landmark + Vec2::new([17.0, 21.5, 26.5, 31.0][pair - 8], 8.5),
                Vec2::new(0.6, 0.0),
            )
        }
        _ => {
            let block = (pair - 12) % 9;
            let ring = ((pair - 12) / 9) as f32;
            (
                corner(block) + Vec2::new(3.4 + 0.9 * ring, 1.1),
                Vec2::new(0.5, 0.2),
            )
        }
    };
    let side = if first { -1.0 } else { 1.0 };
    crate::crowd::Extra {
        from: middle + apart * side,
        to: None,
        offset: (n * 1.37) % 10.0,
        clip: STANDING[slot % STANDING.len()],
        facing: Some(-apart * side),
    }
}

/// Gives every tram stop a second place to wait, at the bench's other end.
///
/// The kit's shelter has one waiting socket and a day plans nobody round
/// anybody else, so two who waited at one stop stood in each other. The second
/// spot is the first one mirrored through the middle of the seats, along the
/// bench, with the same facing and the same node. It is added as the village
/// is read, which leaves the cooked file as it is.
pub fn second_wait_spots(village: &mut ashlar_people_life_bevy::life::Village) {
    let (wait, sit) = ("wait".into(), "sit".into());
    for place in &mut village.places {
        let Some(first) = place.spots.iter().find(|spot| spot.allows(&wait)).cloned() else {
            continue;
        };
        let seats: Vec<Vec2> = place
            .spots
            .iter()
            .filter(|spot| spot.allows(&sit))
            .map(|spot| Vec2::from(spot.at))
            .collect();
        if seats.is_empty() {
            continue;
        }
        #[allow(clippy::cast_precision_loss, reason = "a handful of seats")]
        let middle = seats.iter().sum::<Vec2>() / seats.len() as f32;
        let along = Vec2::from(first.facing).perp();
        let at = Vec2::from(first.at);
        let mut second = first;
        second.at = (at - 2.0 * (at - middle).dot(along) * along).into();
        place.spots.push(second);
    }
}

/// Adds the city's lights.
pub fn plugin(app: &mut App) {
    if !app.world().contains_resource::<crate::crowd::Crowd>() {
        app.insert_resource(crate::crowd::Crowd(CROWD));
    }
    app.insert_resource(SkyShare(0.12)).add_systems(
        PostUpdate,
        (hang, burn, moon_shadow)
            .chain()
            .after(TransformSystems::Propagate),
    );
}

/// The night factor past which the key casts no shadow in the city.
pub const SHADOWLESS: f32 = 0.5;

/// By night the city's key is the moon between towers, lost under the lamps,
/// and its three cascades were over half of the frame's draws for a shadow
/// nobody could see: it casts one by day only. Without its shadow the moon
/// would light every room through its ceiling, so by night it is put out.
fn moon_shadow(
    day: Option<Res<DayCycle>>,
    mut keys: Query<(
        &mut DirectionalLight,
        &mut ashlar_bevy::prelude::AtmosphereKeyLight,
    )>,
) {
    let shadows = night(day.map_or(12.0, |day| day.hour)) <= SHADOWLESS;
    let lux = (!shadows).then_some(0.0);
    for (mut key, mut config) in &mut keys {
        if key.shadow_maps_enabled != shadows {
            key.shadow_maps_enabled = shadows;
        }
        if config.fixed_illuminance != lux {
            config.fixed_illuminance = lux;
        }
    }
}

/// Hang, unlit, the lights of each root drawn whole, once its file has
/// loaded.
#[allow(clippy::type_complexity, reason = "a Bevy query names what it reads")]
fn hang(
    mut commands: Commands,
    buildings: Option<Res<Assets<BakedBuildingAsset>>>,
    roots: Query<(Entity, &AshlarBuilding), (Without<CityLightsHung>, Without<AshlarSpawnBeyond>)>,
) {
    let Some(buildings) = buildings else {
        return;
    };
    for (root, building) in &roots {
        let Some(asset) = buildings.get(&building.building) else {
            continue;
        };
        for (at, [r, g, b], throw, lumens, range) in glows(asset.cooked()) {
            let color = Color::linear_rgb(r, g, b);
            let mut light = commands.spawn((
                Name::new("City light"),
                CityLight { lumens },
                Visibility::Hidden,
                ChildOf(root),
            ));
            match throw {
                Throw::Down(outer) => light.insert((
                    SpotLight {
                        color,
                        intensity: 0.0,
                        range,
                        radius: SOURCE[0],
                        inner_angle: outer * 0.45,
                        outer_angle: outer,
                        shadow_maps_enabled: false,
                        ..default()
                    },
                    Transform::from_translation(at).looking_to(Vec3::NEG_Y, Vec3::Z),
                )),
                Throw::Round => light.insert((
                    PointLight {
                        color,
                        intensity: 0.0,
                        range,
                        radius: SOURCE[1],
                        shadow_maps_enabled: false,
                        ..default()
                    },
                    Transform::from_translation(at),
                )),
            };
        }
        commands.entity(root).insert(CityLightsHung);
    }
}

/// Burn the nearest lights by night and put the rest out.
#[allow(clippy::type_complexity, reason = "a Bevy query names what it reads")]
fn burn(
    day: Option<Res<DayCycle>>,
    quality: Option<Res<ashlar_bevy::prelude::SurfaceQuality>>,
    cameras: Query<&GlobalTransform, With<SliceCamera>>,
    mut lights: Query<(
        &CityLight,
        &GlobalTransform,
        &mut Visibility,
        Option<&mut PointLight>,
        Option<&mut SpotLight>,
    )>,
) {
    let dark = night(day.map_or(12.0, |day| day.hour));
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let budget = if quality.as_deref() == Some(&ashlar_bevy::prelude::SurfaceQuality::HANDHELD) {
        HANDHELD_BUDGET
    } else {
        BUDGET
    };
    let mut ranked: Vec<(f32, usize)> = lights
        .iter()
        .enumerate()
        .map(|(k, (_, at, ..))| (eye.distance(at.translation()), k))
        .filter(|(distance, _)| dark > 0.02 && *distance <= REACH)
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    ranked.truncate(budget);
    let lit: std::collections::HashSet<usize> = ranked.into_iter().map(|(_, k)| k).collect();
    for (k, (light, _, mut visibility, point, spot)) in lights.iter_mut().enumerate() {
        let on = lit.contains(&k);
        visibility.set_if_neq(if on {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        if !on {
            continue;
        }
        let lumens = light.lumens * dark;
        if let Some(mut point) = point
            && (point.intensity - lumens).abs() > 1.0
        {
            point.intensity = lumens;
        }
        if let Some(mut spot) = spot
            && (spot.intensity - lumens).abs() > 1.0
        {
            spot.intensity = lumens;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_throws_the_colour_it_wears() {
        assert_eq!(colour("showcase:neon-magenta"), [1.0, 0.06, 0.62]);
        assert_eq!(colour("showcase:sodium"), [1.0, 0.56, 0.2]);
        // An override's key keeps its definition's name in front.
        assert_eq!(colour("showcase:holo-cyan#12ab"), [0.2, 0.8, 1.0]);
        assert_eq!(colour("library:emissive-strip"), [0.8, 0.9, 1.0]);
    }

    #[test]
    fn a_lobby_is_known_by_its_plan_and_the_pipes_beside_it_are_not_one() {
        assert_eq!(lobby_width("city:tower-18x16-lobby"), Some(18.0));
        assert_eq!(lobby_width("city:tenement-38x12-lobby"), Some(38.0));
        assert_eq!(lobby_width("city:pipes-lobby"), None);
        assert_eq!(lobby_width("city:tower-18x16-floor"), None);
    }

    #[test]
    fn the_crowd_is_the_same_whatever_its_size_and_half_of_it_walks() {
        for index in 0..120 {
            let extra = crowd_place(index);
            assert_eq!(extra, crowd_place(index));
            assert_eq!(extra.to.is_some(), index % 2 == 0, "{index}");
            // Inside the district.
            assert!(extra.from.min_element() > 6.0 && extra.from.max_element() < 174.0);
        }
    }

    #[test]
    fn every_glow_names_a_part_once() {
        for (k, (name, ..)) in GLOWS.iter().enumerate() {
            assert!(GLOWS[..k].iter().all(|(other, ..)| other != name), "{name}");
        }
    }
}
