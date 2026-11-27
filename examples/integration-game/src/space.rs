//! The station's sky and its clock: the space dome, the sun, the
//! environment light the planet gives, and the night shift.
//!
//! In the station the atmosphere's sky, its key light, its fog and its
//! environment light are not spawned. In their place stand
//! `ashlar_bevy`'s space dome, drawn from [`station_space`], one fixed sun
//! low in the west, and the environment light that sky gives.
//! The sun reaches no room: every viewport faces north or east, so the rooms
//! are lit by their own fixtures alone, and the sun lights the hull and the
//! planet's day side.
//!
//! [`DayCycle`](crate::sky::DayCycle) still runs, as the ship's clock. From
//! 22:00 to 06:00 is the night shift ([`night_shift`]): the strips fall to an
//! eighth and turn amber, their lenses with them ([`dim_lenses`]), and the
//! floor guides come on. The lights read it through
//! [`crate::lights::night_at`]. With a section's power off its strips',
//! panels', grow bars' and lamps' lenses go dark ([`power_lenses`]).
use ashlar_bevy::prelude::{
    AntiTilingMaterial, AshlarPlanet, AshlarSpace, AshlarSpaceSkyMaterial, MaterialLibraryAsset,
    space_dome_bundle, space_environment_light,
};
use bevy::{light::GeneratedEnvironmentMapLight, prelude::*};

use crate::{Cascades, SliceCamera};

/// The sun's illuminance, lux. Authored, not physical: two to three stops
/// over a room under its strips, so the hull out of a viewport reads lit.
pub const SUN_LUX: f32 = 1_500.0;

/// What the environment light the planet gives is multiplied by, for every
/// look: the walls keep most of it out, and what comes in through a
/// viewport is the planet's own blue.
pub const PLANETSHINE_GAIN: f32 = 1.0;

/// The fill outside the hull, lux: a light from the planet's side, without
/// shadows, that burns only while the camera is outside. The planet's own
/// light is the environment map's and lights a north flank at about a
/// seventy-fifth of the sun; between the floodlights' pools the flank's
/// lower half drew black, and the map's intensity, once filtered, does not
/// follow the camera out. Without shadows it reaches the rooms seen through
/// a viewport too, as dimly as it lights the hull.
pub const PLANET_FILL_LUX: f32 = 120.0;

/// Marker on the planet's fill light.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PlanetFill;

/// The station's sky: the sun low in the west and behind the hull, the stars
/// and the band at their defaults with the band's pole towards
/// `(0.3, 0.2, 0.93)`, and an earth-like planet below the horizon to the
/// north, 0.48 rad across its radius, gibbous from the north viewports with
/// its terminator on the east limb.
///
/// The sun stands towards `(-0.9, 0.3, -0.2)`, low in the west and a little
/// behind the hull. A sun nearly overhead lights the top of the planet's
/// disc, the only part a north viewport shows, all the way across, and no
/// terminator is in view. From here the planet is lit about two thirds
/// across with the night side on its east limb, and the sun reaches no
/// viewport: they face north and east.
#[must_use]
pub fn station_space() -> AshlarSpace {
    AshlarSpace {
        sun: Vec3::new(-0.9, 0.3, -0.2).normalize(),
        stars: 0.35,
        galaxy: 0.4,
        galaxy_pole: Vec3::new(0.3, 0.2, 0.93).normalize(),
        planet: Some(AshlarPlanet {
            centre: Vec3::new(0.0, -0.45, 0.89).normalize(),
            radius: 0.48,
            luminance: 140.0,
            ..AshlarPlanet::default()
        }),
        ..AshlarSpace::default()
    }
}

/// The night shift's share at `hour`: 0 on the day shift, 1 from 22:00 to
/// 06:00, with a quarter of an hour's fade either side so the lights do not
/// snap.
#[must_use]
pub fn night_shift(hour: f32) -> f32 {
    let hour = hour.rem_euclid(24.0);
    let fade = 0.25;
    if (6.0 + fade..22.0 - fade).contains(&hour) {
        0.0
    } else if hour >= 22.0 || hour < 6.0 {
        1.0
    } else if hour < 12.0 {
        (6.0 + fade - hour) / fade
    } else {
        (hour - (22.0 - fade)) / fade
    }
}

/// Marker on the station's sun.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct StationSun;

/// The space dome, the sun and the camera in `look`, as
/// [`crate::spawn_view_in`] spawns the settlement's sky, sun and camera.
/// Answers the camera.
pub fn spawn_station_view(
    commands: &mut Commands,
    (images, meshes, skies): (
        &mut Assets<Image>,
        &mut Assets<Mesh>,
        &mut Assets<AshlarSpaceSkyMaterial>,
    ),
    look: &crate::look::Look,
    cascades: Cascades,
    at: [f32; 2],
) -> Entity {
    let space = station_space();
    commands.spawn(space_dome_bundle(meshes, skies, &space));
    commands.insert_resource(bevy::light::DirectionalLightShadowMap { size: cascades.map });
    // Space gives no ambient: what is not lit by a fixture, the bounce or the
    // planet's light is dark.
    commands.insert_resource(GlobalAmbientLight {
        brightness: 0.0,
        ..default()
    });
    commands.spawn((
        Name::new("sun"),
        StationSun,
        DirectionalLight {
            illuminance: SUN_LUX,
            color: Color::linear_rgb(1.0, 0.97, 0.92),
            shadow_maps_enabled: true,
            shadow_depth_bias: cascades.bias[0],
            shadow_normal_bias: cascades.bias[1],
            ..default()
        },
        cascades.config(),
        Transform::default().looking_to(-space.sun, Vec3::Y),
    ));
    let light = space_environment_light(
        images,
        &space,
        Some(space.environment_illuminance() * PLANETSHINE_GAIN),
    );
    let camera = crate::spawn_camera(commands, look, false, at);
    commands.entity(camera).insert(light);
    commands.insert_resource(space);
    camera
}

/// Keeps the camera's environment light at the station's sky's illuminance
/// times [`PLANETSHINE_GAIN`], and the lenses of the strips and panels at
/// the shift's colour; registered only in the station.
pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (
            hold_planetshine,
            (power_lenses, dim_lenses).chain(),
            (hang_floods, show_floods).chain(),
            planet_fill,
        ),
    );
}

/// The planet's fill: spawned once from the planet's side, with its light
/// only while the camera is outside the hull, as the floodlights have
/// theirs.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn planet_fill(
    mut commands: Commands,
    space: Option<Res<AshlarSpace>>,
    indoors: Res<crate::lights::Indoors>,
    fills: Query<(Entity, Has<DirectionalLight>), With<PlanetFill>>,
) {
    let Some(planet) = space.as_ref().and_then(|space| space.planet.as_ref()) else {
        return;
    };
    if fills.is_empty() {
        commands.spawn((
            Name::new("planet fill"),
            PlanetFill,
            Transform::default().looking_to(-planet.centre, Vec3::X),
        ));
        return;
    }
    for (fill, lit) in &fills {
        match (indoors.0, lit) {
            (false, false) => {
                commands.entity(fill).insert(DirectionalLight {
                    illuminance: PLANET_FILL_LUX,
                    color: Color::linear_rgb(0.75, 0.85, 1.0),
                    shadow_maps_enabled: false,
                    ..default()
                });
            }
            (true, true) => {
                commands.entity(fill).remove::<DirectionalLight>();
            }
            _ => {}
        }
    }
}

/// What a floodlight's instance id starts with, in the exterior's file: the
/// twin of `integration_content::station::skin::FLOOD`.
pub const FLOOD: &str = "flood-";

/// A floodlight's light, lumens: about 600 lux on the wall in front of it,
/// three and a half metres off, and a sixth of that at the ends of its run.
pub const FLOOD_LUMENS: f32 = 100_000.0;

/// How far a floodlight reaches, metres.
pub const FLOOD_RANGE: f32 = 20.0;

/// A floodlight's cone, inner and outer half angles, radians.
pub const FLOOD_CONE: [f32; 2] = [0.6, 1.1];

/// Marker on a floodlight's light, hung under the exterior's root.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct StationFlood;

/// Marker on a root whose floodlights are hung.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct FloodsHung;

/// Mark the lens of every floodlight of a cooked structure, out of its
/// `+Z`, for [`show_floods`] to light.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn hang_floods(
    mut commands: Commands,
    buildings: Option<Res<Assets<ashlar_bevy::prelude::BakedBuildingAsset>>>,
    roots: Query<
        (Entity, &ashlar_bevy::prelude::AshlarBuilding),
        (
            Without<FloodsHung>,
            Without<ashlar_bevy::prelude::AshlarSpawnBeyond>,
        ),
    >,
) {
    let Some(buildings) = buildings else {
        return;
    };
    for (root, building) in &roots {
        let Some(asset) = buildings.get(&building.building) else {
            continue;
        };
        commands.entity(root).insert(FloodsHung);
        for instance in asset
            .cooked()
            .instances
            .iter()
            .filter(|instance| instance.id.starts_with(FLOOD))
        {
            let at = instance.pose.translation.as_vec3();
            let aim = (instance.pose.rotation * bevy::math::DVec3::Z).as_vec3();
            commands.entity(root).with_child((
                Name::new(instance.id.clone()),
                StationFlood,
                Transform::from_translation(at).looking_to(aim, Vec3::Y),
                Visibility::Inherited,
            ));
        }
    }
}

/// A floodlight's light: a spot casting shadows, so that it lights the hull
/// and what a viewport lets it into, and nothing through a wall.
#[must_use]
pub fn flood_light() -> SpotLight {
    SpotLight {
        intensity: FLOOD_LUMENS,
        range: FLOOD_RANGE,
        color: Color::linear_rgb(1.0, 0.96, 0.88),
        shadow_maps_enabled: true,
        inner_angle: FLOOD_CONE[0],
        outer_angle: FLOOD_CONE[1],
        ..default()
    }
}

/// The floodlights burn only while the camera is outside the hull: each
/// gets its light as the camera goes out and loses it as it comes in. From
/// inside they would light nothing but what a viewport shows of the hull,
/// and a hidden light still drew its shadow maps, three quarters of a
/// millisecond in every room; with no light there the rooms draw as they
/// did before there were any.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn show_floods(
    mut commands: Commands,
    indoors: Res<crate::lights::Indoors>,
    floods: Query<(Entity, Has<SpotLight>), With<StationFlood>>,
) {
    for (flood, lit) in &floods {
        match (indoors.0, lit) {
            (false, false) => {
                commands.entity(flood).insert(flood_light());
            }
            (true, true) => {
                commands.entity(flood).remove::<SpotLight>();
            }
            _ => {}
        }
    }
}

/// Which of the pieces wearing a powered lens material lose its glow with
/// their section's power.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wearers {
    /// Every one.
    All,
    /// The section's own fittings, cooked into its file, such as the floor
    /// lights round the reactor, and the hydroponic trays' grow strips. A
    /// console or a terminal is a loose thing of its own wearing the same
    /// glow, and its screen burns on backup.
    Fittings,
}

/// The lens materials whose light goes out with their section's power
/// ([`crate::lights::StationPower`]), and which of their wearers: the
/// strips' and panels', the grow bars', the reading lamps', and the glow of
/// the floor lights and the trays. A screen, a status lamp, a guide and the
/// reactor's core are on their own supply and keep their glow.
pub const POWERED_LENSES: [(&str, Wearers); 5] = [
    (LENS_KEY, Wearers::All),
    ("station:grow-light", Wearers::All),
    ("station:lamp-warm", Wearers::All),
    ("showcase:core-glow", Wearers::Fittings),
    (WINDOW_KEY, Wearers::All),
];

/// The loose things whose glow is a fitting's: [`Wearers::Fittings`].
pub const FITTING_THINGS: [&str; 1] = ["scifi-hydro-tray"];

/// What [`power_lenses`] remembers.
#[derive(Default)]
pub struct DarkLenses {
    /// Each powered lens material, by its id: the handle it was found
    /// under, once a piece wearing it is seen, its dark twin and which of
    /// its wearers go dark.
    twins: std::collections::HashMap<
        AssetId<AntiTilingMaterial>,
        (
            Option<Handle<AntiTilingMaterial>>,
            Handle<AntiTilingMaterial>,
            Wearers,
        ),
    >,
    /// Each dark twin's id and the lit lens it stands in for.
    lit_of: std::collections::HashMap<AssetId<AntiTilingMaterial>, AssetId<AntiTilingMaterial>>,
    /// Each lens piece's section file, the outermost cooked file over it,
    /// and whether it goes dark with that section when its lens is worn by
    /// [`Wearers::Fittings`].
    files: std::collections::HashMap<Entity, (String, bool)>,
    /// The power last applied.
    power: Option<crate::lights::StationPower>,
}

/// A powered lens goes dark when its section's power is off: every piece
/// wearing one of the [`POWERED_LENSES`] in a section without power wears
/// a twin of it with no glow instead, and its own again when the power
/// comes back. The lens materials are shared by every section, so it is
/// the piece's material that changes, not the material. A loose thing is a
/// root of its own under its section's, so a piece's section is the
/// outermost cooked file over it.
///
/// It runs before [`dim_lenses`], which finds the same lenses by their
/// authored glow and changes the strips' on the night shift.
#[allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn power_lenses(
    power: Option<Res<crate::lights::StationPower>>,
    libraries: Res<Assets<MaterialLibraryAsset>>,
    mut surfaces: ResMut<Assets<AntiTilingMaterial>>,
    mut pieces: ParamSet<(
        Query<(Entity, &mut MeshMaterial3d<AntiTilingMaterial>)>,
        Query<(), Added<MeshMaterial3d<AntiTilingMaterial>>>,
    )>,
    parents: Query<&ChildOf>,
    buildings: Query<&ashlar_bevy::prelude::AshlarBuilding>,
    mut lenses: Local<DarkLenses>,
) {
    let power = power.map_or_else(crate::lights::StationPower::default, |power| *power);
    let glows: Vec<(LinearRgba, Wearers)> = POWERED_LENSES
        .iter()
        .filter_map(|(key, wearers)| {
            libraries
                .iter()
                .find_map(|(_, library)| library.0.materials.get(*key))
                .map(|lens| {
                    let [r, g, b] = lens.emissive;
                    (LinearRgba::rgb(r, g, b), *wearers)
                })
        })
        .collect();
    let found: Vec<(AssetId<AntiTilingMaterial>, AntiTilingMaterial, Wearers)> = surfaces
        .iter()
        .filter(|(id, _)| !lenses.twins.contains_key(id) && !lenses.lit_of.contains_key(id))
        .filter_map(|(id, surface)| {
            glows
                .iter()
                .find(|(glow, _)| *glow == surface.base.emissive)
                .map(|(_, wearers)| (id, surface.clone(), *wearers))
        })
        .collect();
    let new = !found.is_empty();
    for (id, mut dark, wearers) in found {
        dark.base.emissive = LinearRgba::BLACK;
        let dark = surfaces.add(dark);
        lenses.lit_of.insert(dark.id(), id);
        lenses.twins.insert(id, (None, dark, wearers));
    }
    if !new && pieces.p1().is_empty() && lenses.power == Some(power) {
        return;
    }
    lenses.power = Some(power);
    for (entity, mut material) in &mut pieces.p0() {
        let id = material.id();
        let lit = lenses.lit_of.get(&id).copied().unwrap_or(id);
        if !lenses.twins.contains_key(&lit) {
            continue;
        }
        let (file, fitting) = lenses
            .files
            .entry(entity)
            .or_insert_with(|| {
                let files: Vec<String> = parents
                    .iter_ancestors(entity)
                    .filter_map(|ancestor| buildings.get(ancestor).ok())
                    .filter_map(|building| building.building.path())
                    .map(ToString::to_string)
                    .collect();
                let section = files.last().cloned().unwrap_or_default();
                let fitting = files.len() <= 1
                    || files
                        .first()
                        .is_some_and(|own| FITTING_THINGS.iter().any(|thing| own.contains(thing)));
                (section, fitting)
            })
            .clone();
        let Some((handle, dark, wearers)) = lenses.twins.get_mut(&lit) else {
            continue;
        };
        if id == lit && handle.is_none() {
            *handle = Some(material.0.clone());
        }
        let dims = *wearers == Wearers::All || fitting;
        let wanted = if dims && !power.powers(&file) {
            Some(dark.clone())
        } else {
            handle.clone()
        };
        if let Some(wanted) = wanted
            && wanted.id() != id
        {
            material.0 = wanted;
        }
    }
}

/// The key of the material the station's strip and panel lenses wear.
pub const LENS_KEY: &str = "station:light-strip";

/// A lens's glow on the night shift, linear: the strips' amber at about an
/// eighth of the day's lens.
pub const NIGHT_LENS: [f32; 3] = [1.5, 0.72, 0.24];

/// The key of the glow a viewport shows from far outside, where its section
/// no longer draws the room behind it.
pub const WINDOW_KEY: &str = "station:window-lit";

/// A viewport's glow from outside on the night shift, linear: the room's
/// amber strips at about an eighth of the day's light, through the glass.
pub const NIGHT_WINDOW: [f32; 3] = [1.0, 0.55, 0.22];

/// The glows that follow the night shift, and what each turns to by night.
pub const NIGHT_GLOWS: [(&str, [f32; 3]); 2] = [(LENS_KEY, NIGHT_LENS), (WINDOW_KEY, NIGHT_WINDOW)];

/// The lens glow at night share `night` for a lens authored `day`.
#[must_use]
pub fn lens_glow(day: [f32; 3], night: f32) -> [f32; 3] {
    glow_towards(day, NIGHT_LENS, night)
}

/// A glow authored `day` at night share `night`, on its way to `by_night`.
#[must_use]
pub fn glow_towards(day: [f32; 3], by_night: [f32; 3], night: f32) -> [f32; 3] {
    let n = night.clamp(0.0, 1.0);
    std::array::from_fn(|k| day[k] + (by_night[k] - day[k]) * n)
}

/// What [`dim_lenses`] remembers: the night share last written, in 32nds,
/// and each glowing material's authored glow and its glow by night.
#[derive(Default)]
pub struct Lenses {
    written: Option<u8>,
    authored: std::collections::HashMap<AssetId<AntiTilingMaterial>, (LinearRgba, [f32; 3])>,
}

/// The strips' and panels' lenses follow their lights on the night shift,
/// and the viewports' glow from outside with them. The glow is baked into
/// its material, and without this the lens burns white over a light that
/// is an eighth of the day's and amber. Every surface material whose glow
/// is the library's for one of [`NIGHT_GLOWS`] is found once and its glow
/// written again when the night share moves a 32nd.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a share in 0..=1 times 32"
)]
pub fn dim_lenses(
    day: Option<Res<crate::sky::DayCycle>>,
    libraries: Res<Assets<MaterialLibraryAsset>>,
    mut surfaces: ResMut<Assets<AntiTilingMaterial>>,
    mut lenses: Local<Lenses>,
) {
    let glows: Vec<(LinearRgba, [f32; 3])> = NIGHT_GLOWS
        .iter()
        .filter_map(|(key, by_night)| {
            libraries
                .iter()
                .find_map(|(_, library)| library.0.materials.get(*key))
                .map(|lens| {
                    let [r, g, b] = lens.emissive;
                    (LinearRgba::rgb(r, g, b), *by_night)
                })
        })
        .collect();
    if glows.is_empty() {
        return;
    }
    let mut found = false;
    for (id, surface) in surfaces.iter() {
        if lenses.authored.contains_key(&id) {
            continue;
        }
        if let Some(glow) = glows
            .iter()
            .find(|(authored, _)| surface.base.emissive == *authored)
        {
            lenses.authored.insert(id, *glow);
            found = true;
        }
    }
    let night = crate::lights::night_at(
        crate::place::Place::Station,
        day.map_or(12.0, |day| day.hour),
    );
    let step = (night.clamp(0.0, 1.0) * 32.0).round() as u8;
    if !found && lenses.written == Some(step) {
        return;
    }
    lenses.written = Some(step);
    for (id, (day_glow, by_night)) in &lenses.authored {
        let [r, g, b] = glow_towards(
            [day_glow.red, day_glow.green, day_glow.blue],
            *by_night,
            f32::from(step) / 32.0,
        );
        let glow = LinearRgba::rgb(r, g, b);
        if surfaces.get(*id).is_some_and(|s| s.base.emissive != glow)
            && let Some(mut surface) = surfaces.get_mut(*id)
        {
            surface.base.emissive = glow;
        }
    }
}

/// The environment light's intensity, written back if anything moved it.
fn hold_planetshine(
    space: Option<Res<AshlarSpace>>,
    mut cameras: Query<&mut GeneratedEnvironmentMapLight, With<SliceCamera>>,
) {
    let Some(space) = space else {
        return;
    };
    let wanted = space.environment_illuminance() * PLANETSHINE_GAIN;
    for mut light in &mut cameras {
        if (light.intensity - wanted).abs() > 0.01 {
            light.intensity = wanted;
        }
    }
}
