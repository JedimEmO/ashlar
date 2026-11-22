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
//! [`crate::lights::night_at`].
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
    app.add_systems(Update, (hold_planetshine, dim_lenses));
}

/// The key of the material the station's strip and panel lenses wear.
pub const LENS_KEY: &str = "station:light-strip";

/// A lens's glow on the night shift, linear: the strips' amber at about an
/// eighth of the day's lens.
pub const NIGHT_LENS: [f32; 3] = [1.5, 0.72, 0.24];

/// The lens glow at night share `night` for a lens authored `day`.
#[must_use]
pub fn lens_glow(day: [f32; 3], night: f32) -> [f32; 3] {
    let n = night.clamp(0.0, 1.0);
    std::array::from_fn(|k| day[k] + (NIGHT_LENS[k] - day[k]) * n)
}

/// What [`dim_lenses`] remembers: the night share last written, in 32nds,
/// and each lens material's authored glow.
#[derive(Default)]
pub struct Lenses {
    written: Option<u8>,
    authored: std::collections::HashMap<AssetId<AntiTilingMaterial>, LinearRgba>,
}

/// The strips' and panels' lenses follow their lights on the night shift.
/// The lens glow is baked into its material, and without this the lens
/// burns white over a light that is an eighth of the day's and amber. Every
/// surface material whose glow is the library's [`LENS_KEY`] is found once
/// and its glow written again when the night share moves a 32nd.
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
    let Some(lens) = libraries
        .iter()
        .find_map(|(_, library)| library.0.materials.get(LENS_KEY))
    else {
        return;
    };
    let authored = LinearRgba::rgb(lens.emissive[0], lens.emissive[1], lens.emissive[2]);
    let mut found = false;
    for (id, surface) in surfaces.iter() {
        if !lenses.authored.contains_key(&id) && surface.base.emissive == authored {
            lenses.authored.insert(id, authored);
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
    for (id, day_glow) in &lenses.authored {
        let [r, g, b] = lens_glow(
            [day_glow.red, day_glow.green, day_glow.blue],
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
