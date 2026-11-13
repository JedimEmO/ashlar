//! The gallery's daylight studio: one sun, the sky it stands in and a
//! mid-grey ground, exposed so a pale wall in the sun keeps its texture.
//!
//! The rig [`viewer::setup`](crate::viewer::setup) builds is the viewer's:
//! a 14 000 lux key, a blue directional fill, a blue sky cubemap and a blue
//! ground, at Bevy's default exposure (EV100 9.7) through ACES on an LDR
//! target. Under it a pale wall facing the sun leaves the tonemapper at its
//! shoulder, which is white, while the shadow side is lit by blue alone, so
//! every material reads as white-or-blue-grey and none as its own colour.
//!
//! The studio keeps the rig's light *levels* — the key is still the 14 000
//! the rest of the preview is calibrated against, interiors, emissive and
//! the `--reference-key` captures included — and changes how they are seen:
//!
//! - **Sun and sky at a daylight ratio.** The sky is an environment map
//!   whose upward irradiance is [`SKY_LUX`], about a third of what the sun
//!   puts on the ground at its 46° elevation (10 100 lux), which is a clear
//!   day's ratio (direct to diffuse on a horizontal surface of about 3:1 to
//!   6:1, the low end with some haze). The
//!   shadowless directional fill goes: the sky fills from every direction
//!   it can see, and the screen-space ambient occlusion the camera already
//!   has darkens that fill in corners and reveals, which a directional fill
//!   is never darkened by.
//! - **A ground that bounces what it is lit by.** The plane is a neutral
//!   [`GROUND_ALBEDO`] grey, and the lower half of the environment map is
//!   that grey lit by the sun and the sky, so the underside of an eave sees
//!   the warm-grey bounce a real one does.
//! - **The sky as the backdrop, and a horizon with no edge.** The skybox is
//!   the same sky at the same intensity, so what is seen behind the model is
//!   the sky that lights it; below the horizon it holds the haze the sky has
//!   at the horizon. The plane goes into that haze by distance fog of the
//!   same colour, starting past the far side of the model and complete
//!   before the plane's edge, so the ground runs out to a soft horizon
//!   instead of ending in a line.
//! - **Shadows that reach the model.** The viewer stops its sun shadows at
//!   600 m; the gallery stands off a city further than that, so the studio
//!   gives the sun cascades that reach the far side of the model.
//! - **An exposure for the sun, and a neutral display transform.** The
//!   camera renders to an HDR target at [`EV100`] and maps it with
//!   [`TONEMAPPING`], which leaves everything below about 0.76 as the
//!   material's own colour and rolls off only above it. The old ACES fit
//!   lifts contrast, shifts hue and desaturates its whole upper half, which
//!   is where every lit pale wall sat. The HDR target also means the
//!   skybox goes through the same transform as the model.
//!
//! By night the studio is not used: the night rig is the picture of emissive
//! surfaces it was tuned to be, and has its own sky and bloom.
use bevy::{
    asset::RenderAssetUsages,
    camera::{Exposure, Hdr},
    core_pipeline::tonemapping::Tonemapping,
    light::{GeneratedEnvironmentMapLight, Skybox},
    prelude::*,
    render::render_resource::{
        Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    },
};

use crate::viewer::{DAY_AMBIENT, PreviewObject, Rig, RigRole};

/// The camera's exposure, as EV at ISO 100.
///
/// Sunny 16 scaled to the rig's sun, opened up 1.6 stops. Sunny 16 is EV 15
/// for a 100 000 lux sun; the rig's sun is 14 000, 2.8 stops less, so the
/// same exposure is EV 12.2. That is right for a photograph and dark for a
/// gallery whose job is to show the shadow side of a building too, so the
/// studio opens up until the brightest pale wall in the gallery (a 0.6
/// albedo limestone or lime render facing the sun) sits in the tonemapper's
/// roll-off without reaching white. Chosen by looking at the renders; one
/// tenth of a stop either way is taste.
pub(crate) const EV100: f32 = 10.6;

/// What the sky alone puts on an upward-facing surface, in lux, at the rig's
/// default ambient. A `--reference-ambient` scales it by the same ratio as
/// it scaled the old fill.
pub(crate) const SKY_LUX: f32 = 3_200.0;

/// The ground plane's albedo: a neutral grey a little under photographic
/// mid-grey (0.18), between dry concrete (about 0.3) and asphalt (about
/// 0.1), close to bare soil or short grass. Dark enough that a pale wall
/// stands off it and a dark one is not a cut-out on it; it neither tints the
/// model nor throws a bright bounce up its walls.
pub(crate) const GROUND_ALBEDO: f32 = 0.15;

/// How many times wider the studio's ground is than the plane `setup` lays,
/// which is three of the model's diagonals across.
const GROUND_REACH: f32 = 12.0;

/// Where the ground has gone into the haze, as a fraction of the way from the
/// camera to the plane's nearest edge. Beyond it the plane is the colour of
/// the backdrop at the horizon, so its edge is not a line.
const HAZE_END: f32 = 0.85;

/// How far past the camera's distance to the model's centre the haze may
/// start, in the model's diagonals: past the far side of the model from any
/// view, so the haze is on the ground behind it and never on the model.
const HAZE_CLEARANCE: f32 = 0.6;

/// Where the haze starts, as a fraction of where it ends, when that is
/// further than [`HAZE_CLEARANCE`]: the ground is ground until a few degrees
/// under the horizon and goes pale only there, as a far horizon does.
const HAZE_START: f32 = 0.45;

/// The sun's colour, in linear RGB: about 5 500 K, a midday sun with some
/// atmosphere under it. The sky is the cool part of daylight; the sun is
/// the warm part.
pub(crate) const SUN_COLOR: [f32; 3] = [1.0, 0.96, 0.91];

/// The display transform.
pub(crate) const TONEMAPPING: Tonemapping = Tonemapping::KhronosPbrNeutral;

/// The sky at the zenith and at the horizon, in linear RGB, before the map
/// is scaled to [`SKY_LUX`]. A clear but hazy sky: blue overhead, pale and
/// about twice as bright at the horizon. Desaturated against a physical clear
/// sky on purpose: the studio is for seeing a material's own colour, and a
/// shadow lit by a deep blue sky reads as a blue material.
const ZENITH: Vec3 = Vec3::new(0.66, 0.76, 1.0);
const HORIZON: Vec3 = Vec3::new(1.75, 1.80, 1.86);

/// How much brighter the sky is around the sun, and how tight that is.
const CIRCUMSOLAR: f32 = 1.4;
const CIRCUMSOLAR_POWER: i16 = 6;

/// Edge resolution of each cubemap face, in texels. The map is smooth; the
/// skybox is soft at this size and the diffuse convolution does not care.
const SIDE: u32 = 64;

/// The studio, worked out from the rig the gallery was asked for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Studio {
    /// The sun's illuminance on a surface facing it, in lux.
    pub sun_lux: f32,
    /// The sky's illuminance on an upward-facing surface, in lux.
    pub sky_lux: f32,
}

impl Studio {
    /// The studio for `rig`, or `None` by night.
    pub(crate) fn for_rig(rig: &Rig) -> Option<Self> {
        (!rig.night).then(|| Self {
            sun_lux: rig.key.0,
            sky_lux: SKY_LUX * rig.ambient / DAY_AMBIENT,
        })
    }

    /// The sky's radiance along `dir` (unit, world space, y up), for a sun
    /// along `sun` (unit, toward the sun), on an arbitrary scale.
    fn sky(dir: Vec3, sun: Vec3) -> Vec3 {
        let up = dir.y.max(0.0);
        let horizon = (1.0 - up).powi(5);
        let circumsolar = dir.dot(sun).max(0.0).powi(i32::from(CIRCUMSOLAR_POWER)) * CIRCUMSOLAR;
        ZENITH.lerp(HORIZON, horizon) + Vec3::from_array(SUN_COLOR) * circumsolar
    }

    /// The environment map, as radiance in units of [`Self::sky_lux`]: an
    /// upward-facing surface under its upper half is lit by exactly one, so
    /// the map's intensity is the sky's illuminance in lux.
    ///
    /// The lower half is the ground the model stands on: [`GROUND_ALBEDO`]
    /// lit by the sun along `sun` and by the sky, as a Lambertian surface
    /// sends it back, `albedo × illuminance / π`. It fades into the horizon
    /// over the last few degrees, which is the haze between the camera and a
    /// far horizon and hides where the plane ends.
    pub(crate) fn radiance(self, dir: Vec3, sun: Vec3, sky_scale: f32) -> Vec3 {
        if dir.y >= 0.0 {
            return Self::sky(dir, sun) * sky_scale;
        }
        let ground_lit = 1.0 + self.sun_lux * sun.y.max(0.0) / self.sky_lux.max(1.0);
        let ground = Vec3::from_array(SUN_COLOR).lerp(Vec3::ONE, 0.5)
            * (GROUND_ALBEDO * ground_lit / std::f32::consts::PI);
        let fade = smoothstep(0.0, 0.06, -dir.y);
        Self::haze(dir, sun, sky_scale).lerp(ground, fade)
    }

    /// The backdrop along `dir`: the sky above the horizon and, below it, the
    /// haze the sky has at the horizon in that azimuth. The ground plane fades
    /// into the same haze before its edge (see [`dress`]), so the camera sees
    /// one ground that ends nowhere. The lit ground is in [`Self::radiance`],
    /// which is what lights the model; the backdrop is only what is seen.
    pub(crate) fn backdrop(dir: Vec3, sun: Vec3, sky_scale: f32) -> Vec3 {
        if dir.y >= 0.0 {
            Self::sky(dir, sun) * sky_scale
        } else {
            Self::haze(dir, sun, sky_scale)
        }
    }

    /// The sky at the horizon in `dir`'s azimuth.
    fn haze(dir: Vec3, sun: Vec3, sky_scale: f32) -> Vec3 {
        Self::sky(Vec3::new(dir.x, 0.0, dir.z).normalize_or_zero(), sun) * sky_scale
    }

    /// What the unscaled sky puts on an upward-facing surface, by luminance:
    /// the factor that makes [`Self::radiance`]'s upper half integrate to one.
    pub(crate) fn sky_scale(sun: Vec3) -> f32 {
        let mut irradiance = Vec3::ZERO;
        for_each_texel(|dir, solid_angle| {
            if dir.y > 0.0 {
                irradiance += Self::sky(dir, sun) * dir.y * solid_angle;
            }
        });
        1.0 / luminance(irradiance)
    }

    /// The sky and the lit ground as a six-face HDR cubemap: the environment
    /// light.
    pub(crate) fn cubemap(self, sun: Vec3) -> Image {
        let scale = Self::sky_scale(sun);
        cube(|dir| self.radiance(dir, sun, scale))
    }

    /// The sky and the haze below it as a six-face HDR cubemap: the skybox.
    pub(crate) fn backdrop_cubemap(sun: Vec3) -> Image {
        let scale = Self::sky_scale(sun);
        cube(|dir| Self::backdrop(dir, sun, scale))
    }
}

/// A six-face HDR cubemap of `radiance`, a function of the world direction.
///
/// Bevy samples a cubemap at the world direction with its z negated (cube
/// maps are left-handed; `skybox.wgsl` and `environment_map.wgsl` both say
/// so), so the texel at cube direction `(x, y, z)` holds the world direction
/// `(x, y, -z)`. Without that the sky's bright side faces away from the sun.
fn cube(radiance: impl Fn(Vec3) -> Vec3) -> Image {
    let mut data = Vec::with_capacity((SIDE * SIDE * 6 * 8) as usize);
    for_each_texel(|dir, _| {
        let radiance = radiance(world_direction(dir));
        for channel in [radiance.x, radiance.y, radiance.z, 1.0] {
            data.extend_from_slice(&f16_bits(channel).to_le_bytes());
        }
    });
    let mut image = Image::new(
        Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::default(),
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    image
}

/// The world direction a cubemap texel at cube direction `dir` is sampled
/// for. Its own inverse.
fn world_direction(dir: Vec3) -> Vec3 {
    Vec3::new(dir.x, dir.y, -dir.z)
}

/// Dress the scene [`viewer::setup`](crate::viewer::setup) spawned in the
/// studio: the sun's colour and a shadow reach that covers the model from
/// `distance`, no directional fill, a grey ground that goes into the haze
/// before its edge, and on the camera the sky, the exposure and the display
/// transform. `distance` is how far the camera stands from the model's centre.
pub(crate) fn dress(world: &mut World, studio: Studio, distance: f32) {
    let mut sun = Vec3::new(-10.0, 18.0, -14.0).normalize();
    let mut keys = Vec::new();
    let mut fills = Vec::new();
    let mut grounds = Vec::new();
    let mut roles = world.query_filtered::<(Entity, &RigRole, &Transform), With<PreviewObject>>();
    for (entity, role, transform) in roles.iter(world) {
        match role {
            // A directional light shines along its forward axis, so the sun
            // is behind it.
            RigRole::Key => {
                sun = transform.back().as_vec3();
                keys.push(entity);
            }
            RigRole::Fill => fills.push(entity),
            RigRole::Ground => grounds.push(entity),
        }
    }
    for entity in fills {
        world.despawn(entity);
    }
    let diagonal = crate::viewer::bounds(&world.resource::<crate::viewer::Preview>().0)
        .map_or(1.0, |(min, max)| (max - min).as_vec3().length().max(1.0));
    let shadows = shadow_reach(diagonal, distance).map(|reach| reach.build());
    for entity in keys {
        let mut key = world.entity_mut(entity);
        if let Some(mut light) = key.get_mut::<DirectionalLight>() {
            let [r, g, b] = SUN_COLOR;
            light.color = Color::linear_rgb(r, g, b);
            light.illuminance = studio.sun_lux;
        }
        if let Some(cascades) = &shadows {
            key.insert(cascades.clone());
        }
    }
    let ground = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color: Color::linear_rgb(GROUND_ALBEDO, GROUND_ALBEDO, GROUND_ALBEDO),
            perceptual_roughness: 0.95,
            reflectance: 0.35,
            ..default()
        });
    let has_ground = !grounds.is_empty();
    for entity in grounds {
        let mut plane = world.entity_mut(entity);
        plane.insert(MeshMaterial3d(ground.clone()));
        // Far enough out that the haze has taken it before it ends.
        if let Some(mut transform) = plane.get_mut::<Transform>() {
            transform.scale = Vec3::new(GROUND_REACH, 1.0, GROUND_REACH);
        }
    }
    let (lighting, backdrop) = {
        let mut images = world.resource_mut::<Assets<Image>>();
        (
            images.add(studio.cubemap(sun)),
            images.add(Studio::backdrop_cubemap(sun)),
        )
    };
    let haze = studio.haze_fog(sun, diagonal, distance);
    let cameras = world
        .query_filtered::<Entity, With<Camera3d>>()
        .iter(world)
        .collect::<Vec<_>>();
    for camera in cameras {
        let mut camera = world.entity_mut(camera);
        camera.insert((
            Hdr,
            Exposure { ev100: EV100 },
            TONEMAPPING,
            GeneratedEnvironmentMapLight {
                environment_map: lighting.clone(),
                intensity: studio.sky_lux,
                ..default()
            },
            Skybox {
                image: Some(backdrop.clone()),
                brightness: studio.sky_lux,
                rotation: Quat::IDENTITY,
            },
        ));
        // Only where there is a plane to fade: a terrain scene without one
        // keeps its own far edge, and fog on it would be fog on the model.
        if has_ground {
            camera.insert(haze.clone());
        }
    }
}

/// The key's cascades when the viewer's own do not reach the far side of the
/// model from the gallery camera, or `None` when they do. The viewer stops
/// its shadows at three diagonals or 600 m, whichever is less, which leaves a
/// city seen from 700 m with none at all. The far bound here is the far side
/// of the model, and the first cascade ends at its near side, so the
/// cascades are spent on the model and not on the empty ground in front.
fn shadow_reach(diagonal: f32, distance: f32) -> Option<bevy::light::CascadeShadowConfigBuilder> {
    let viewer = (diagonal * 3.0).clamp(25.0, 600.0);
    let far = distance + diagonal * HAZE_CLEARANCE;
    (far > viewer).then(|| bevy::light::CascadeShadowConfigBuilder {
        num_cascades: 4,
        maximum_distance: far,
        first_cascade_far_bound: (distance - diagonal * HAZE_CLEARANCE)
            .max((diagonal * 0.35).clamp(4.0, 120.0)),
        ..default()
    })
}

impl Studio {
    /// The haze the ground goes into: distance fog in the colour of the
    /// backdrop at the horizon, from just past the model to just before the
    /// plane's nearest edge.
    ///
    /// Fog colour is added after exposure, so it is the backdrop's radiance
    /// times the skybox brightness times the exposure, which is what the
    /// skybox shows. The circumsolar brightening is the fog's own
    /// directional-light term, which adds the sun's colour times its
    /// illuminance times the exposure times this colour, at the sky's power.
    pub(crate) fn haze_fog(self, sun: Vec3, diagonal: f32, distance: f32) -> DistanceFog {
        let exposure = Exposure { ev100: EV100 }.exposure();
        let scale = Self::sky_scale(sun) * self.sky_lux * exposure;
        let horizon = HORIZON * scale;
        let glow = CIRCUMSOLAR * scale / self.sun_lux.max(1.0);
        let reach = diagonal * 3.0 * GROUND_REACH * 0.5;
        let clear = distance + diagonal * HAZE_CLEARANCE;
        let end = ((reach - distance) * HAZE_END).max(clear * 1.5);
        let start = (end * HAZE_START).max(clear);
        DistanceFog {
            color: Color::linear_rgb(horizon.x, horizon.y, horizon.z),
            directional_light_color: Color::linear_rgb(glow, glow, glow),
            directional_light_exponent: f32::from(CIRCUMSOLAR_POWER),
            falloff: FogFalloff::Linear { start, end },
        }
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Rec. 709 luminance of a linear colour.
fn luminance(colour: Vec3) -> f32 {
    colour.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// Visit every texel of a [`SIDE`]-square cubemap in upload order (faces
/// `+X, -X, +Y, -Y, +Z, -Z`, rows top to bottom), with its outward unit
/// direction and the solid angle it covers.
#[expect(
    clippy::cast_precision_loss,
    reason = "cubemap texel coordinates are far below f32's exact range"
)]
fn for_each_texel(mut visit: impl FnMut(Vec3, f32)) {
    let step = 2.0 / SIDE as f32;
    for face in 0..6 {
        for row in 0..SIDE {
            let v = (row as f32 + 0.5) * step - 1.0;
            for column in 0..SIDE {
                let u = (column as f32 + 0.5) * step - 1.0;
                let raw = match face {
                    0 => Vec3::new(1.0, -v, -u),
                    1 => Vec3::new(-1.0, -v, u),
                    2 => Vec3::new(u, 1.0, v),
                    3 => Vec3::new(u, -1.0, -v),
                    4 => Vec3::new(u, -v, 1.0),
                    _ => Vec3::new(-u, -v, -1.0),
                };
                let length = raw.length();
                visit(raw / length, step * step / (length * length * length));
            }
        }
    }
}

/// A non-negative radiance as IEEE 754 half-precision bits: rounded to
/// nearest, clamped to the largest finite half, and flushed to zero below
/// the smallest normal one (6.1e-5, black at any exposure the studio uses).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "bit packing of a value already clamped into half's range"
)]
fn f16_bits(value: f32) -> u16 {
    if value.is_nan() || value <= 0.0 {
        return 0;
    }
    let bits = value.min(65_504.0).to_bits();
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    if exponent <= 0 {
        return 0;
    }
    let mantissa = bits & 0x007f_ffff;
    let rounding = (mantissa >> 12) & 1;
    (((exponent as u32) << 10 | (mantissa >> 13)) + rounding) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::KeyLight;

    fn sun() -> Vec3 {
        Vec3::new(-10.0, 18.0, -14.0).normalize()
    }

    fn studio() -> Studio {
        Studio::for_rig(&Rig::new(false, None, None)).expect("a day studio")
    }

    #[test]
    fn there_is_no_studio_by_night() {
        assert!(Studio::for_rig(&Rig::new(true, None, None)).is_none());
    }

    #[test]
    fn the_overrides_scale_the_sun_and_the_sky() {
        let default = studio();
        assert!((default.sun_lux - KeyLight::default().0).abs() < f32::EPSILON);
        assert!((default.sky_lux - SKY_LUX).abs() < f32::EPSILON);
        let close = Studio::for_rig(&Rig::new(false, Some(6500.0), Some(150.0))).expect("day");
        assert!((close.sun_lux - 6500.0).abs() < f32::EPSILON);
        assert!((close.sky_lux - SKY_LUX * 150.0 / DAY_AMBIENT).abs() < 1e-3);
    }

    #[test]
    fn the_sun_and_the_sky_light_the_ground_at_a_clear_days_ratio() {
        // Direct to diffuse on a horizontal surface on a clear day, with the
        // sun this high, is between about 3:1 and 6:1. Outside that the
        // shadows are either holes or barely there.
        let studio = studio();
        let ratio = studio.sun_lux * sun().y / studio.sky_lux;
        assert!((3.0..=6.0).contains(&ratio), "sun to sky {ratio}");
    }

    #[test]
    fn the_upper_half_of_the_map_puts_one_unit_on_an_upward_surface() {
        let studio = studio();
        let scale = Studio::sky_scale(sun());
        let mut irradiance = Vec3::ZERO;
        for_each_texel(|dir, solid_angle| {
            if dir.y > 0.0 {
                irradiance += studio.radiance(dir, sun(), scale) * dir.y * solid_angle;
            }
        });
        assert!((luminance(irradiance) - 1.0).abs() < 1e-3, "{irradiance:?}");
        // A cubemap's texels cover the sphere.
        let mut total = 0.0;
        for_each_texel(|_, solid_angle| total += solid_angle);
        assert!((total - 4.0 * std::f32::consts::PI).abs() < 1e-2, "{total}");
    }

    #[test]
    fn the_ground_in_the_map_is_the_plane_lit_by_sun_and_sky() {
        // What the plane sends back, looked at straight down: albedo times
        // what lands on it, over pi. The skybox's ground and the plane's
        // far edge meet where this holds.
        let studio = studio();
        let down = studio.radiance(Vec3::NEG_Y, sun(), Studio::sky_scale(sun()));
        let lit = (studio.sun_lux * sun().y + studio.sky_lux) / studio.sky_lux;
        let expected = GROUND_ALBEDO * lit / std::f32::consts::PI;
        assert!(
            (luminance(down) - expected).abs() < 0.03 * expected,
            "{down:?} against {expected}"
        );
    }

    #[test]
    fn the_studio_is_close_to_neutral() {
        // A tinted rig tints every material. The sky may be cool and the sun
        // warm, but neither by much, and the ground not at all.
        let studio = studio();
        let scale = Studio::sky_scale(sun());
        let mut irradiance = Vec3::ZERO;
        for_each_texel(|dir, solid_angle| {
            if dir.y > 0.0 {
                irradiance += studio.radiance(dir, sun(), scale) * dir.y * solid_angle;
            }
        });
        assert!(
            irradiance.z / irradiance.x < 1.35,
            "the sky fill is blue: {irradiance:?}"
        );
        let sun_colour = Vec3::from_array(SUN_COLOR);
        assert!(sun_colour.x / sun_colour.z < 1.25, "{sun_colour:?}");
        let ground = studio.radiance(Vec3::NEG_Y, sun(), scale);
        assert!(
            ground.max_element() / ground.min_element() < 1.1,
            "{ground:?}"
        );
    }

    /// Khronos PBR Neutral on a grey value, as Bevy's
    /// `tonemapping_shared.wgsl` writes it: a small toe, the identity up to
    /// 0.76, and a roll-off that reaches one only at infinity.
    fn pbr_neutral(grey: f32) -> f32 {
        const START: f32 = 0.8 - 0.04;
        let offset = if grey < 0.08 {
            grey - 6.25 * grey * grey
        } else {
            0.04
        };
        let peak = grey - offset;
        if peak < START {
            return peak;
        }
        let d = 1.0 - START;
        1.0 - d * d / (peak + d - START)
    }

    #[test]
    fn a_sunlit_pale_wall_rolls_off_without_going_white() {
        // A 0.6-albedo limestone wall turned to face the sun's azimuth, so the
        // sun meets it at its elevation: the brightest vertical surface the
        // gallery shows. On it the sun, half the sky, and half the ground's
        // bounce, which the map holds as its lower hemisphere.
        let studio = studio();
        let exposure = Exposure { ev100: EV100 }.exposure();
        let elevation = sun().y.asin();
        let scale = Studio::sky_scale(sun());
        let ground = luminance(studio.radiance(Vec3::NEG_Y, sun(), scale)) * studio.sky_lux;
        let irradiance = studio.sun_lux * elevation.cos()
            + 0.5 * studio.sky_lux
            + 0.5 * std::f32::consts::PI * ground;
        let display =
            |albedo: f32| pbr_neutral(albedo * irradiance / std::f32::consts::PI * exposure);
        let wall = display(0.6);
        assert!(wall < 0.95, "a sunlit pale wall displays at {wall}");
        // Texture, in what the eye sees: sRGB code values. A 0.6 wall is near
        // white and keeps only about two codes per tenth of albedo, so the
        // check is on an ordinary pale limestone or render (0.45): a stone a
        // tenth darker than its neighbours is still several codes darker.
        let (pale, darker) = (code(display(0.45)), code(display(0.405)));
        assert!(pale < 245.0, "a sunlit 0.45 wall displays at {pale}");
        assert!(pale - darker >= 5.0, "{pale} against {darker}");
        // And a mid-grey wall in shadow, lit by half the sky and the ground,
        // is a dark grey rather than black.
        let shadow = pbr_neutral(
            0.18 * (0.5 * studio.sky_lux + 0.5 * std::f32::consts::PI * ground)
                / std::f32::consts::PI
                * exposure,
        );
        assert!(
            code(shadow) > 50.0,
            "a mid-grey wall in shadow displays at {shadow}"
        );
        let sunlit = display(0.18);
        assert!(
            sunlit > 3.0 * shadow,
            "{sunlit} in the sun, {shadow} in shadow"
        );
    }

    /// A linear display value as an sRGB code value, 0 to 255.
    fn code(linear: f32) -> f32 {
        let encoded = if linear <= 0.003_130_8 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        255.0 * encoded
    }

    #[test]
    fn half_floats_round_trip_the_values_the_map_holds() {
        assert_eq!(f16_bits(0.0), 0);
        assert_eq!(f16_bits(-1.0), 0);
        assert_eq!(f16_bits(f32::NAN), 0);
        assert_eq!(f16_bits(1.0), 0x3c00);
        assert_eq!(f16_bits(0.5), 0x3800);
        assert_eq!(f16_bits(2.0), 0x4000);
        assert_eq!(f16_bits(65_504.0), 0x7bff);
        assert_eq!(f16_bits(1.0e9), 0x7bff);
        // 1 + 2^-11 is halfway between two halves and rounds up.
        assert_eq!(f16_bits(1.000_488_3), 0x3c01);
    }

    /// Half-precision bits back to a float (normal numbers and zero only,
    /// which is all [`f16_bits`] writes).
    fn half(bits: u16) -> f32 {
        if bits.trailing_zeros() >= 15 {
            return 0.0;
        }
        let exponent = i32::from((bits >> 10) & 0x1f) - 15;
        let mantissa = f32::from(bits & 0x3ff) / 1024.0;
        (1.0 + mantissa) * 2f32.powi(exponent)
    }

    /// The texel of `image` whose cube direction is nearest `cube_dir`.
    fn texel(image: &Image, cube_dir: Vec3) -> Vec3 {
        let cube_dir = cube_dir.normalize();
        let (mut best, mut best_dot, mut index) = (0, -2.0, 0);
        for_each_texel(|dir, _| {
            if dir.dot(cube_dir) > best_dot {
                best_dot = dir.dot(cube_dir);
                best = index;
            }
            index += 1;
        });
        let data = image.data.as_ref().expect("cubemap data");
        let channel = |c: usize| {
            let at = best * 8 + c * 2;
            half(u16::from_le_bytes([data[at], data[at + 1]]))
        };
        Vec3::new(channel(0), channel(1), channel(2))
    }

    #[test]
    fn the_sky_is_brightest_where_bevy_looks_for_the_sun() {
        // Bevy samples a cubemap at the world direction with z negated, so the
        // world direction toward the sun is the texel at (x, y, -z). Stored
        // the other way round the glow sits 68 degrees of azimuth from the
        // sun that casts the shadows.
        let image = studio().cubemap(sun());
        let toward = texel(&image, Vec3::new(sun().x, sun().y, -sun().z));
        let mirrored = texel(&image, sun());
        assert!(
            luminance(toward) > 1.2 * luminance(mirrored),
            "{toward:?} toward the sun, {mirrored:?} mirrored"
        );
        let backdrop = Studio::backdrop_cubemap(sun());
        let toward = texel(&backdrop, Vec3::new(sun().x, sun().y, -sun().z));
        let mirrored = texel(&backdrop, sun());
        assert!(luminance(toward) > 1.2 * luminance(mirrored));
    }

    #[test]
    fn the_backdrop_below_the_horizon_is_the_horizon() {
        // The plane hazes into this colour before its edge, so the backdrop
        // under the horizon has to be it too, in every azimuth.
        let scale = Studio::sky_scale(sun());
        for azimuth in [0.0_f32, 1.0, 2.0, 3.0, 4.0, 5.0] {
            let level = Vec3::new(azimuth.cos(), 0.0, azimuth.sin());
            let below = Vec3::new(level.x, -0.05, level.z).normalize();
            let deep = Vec3::new(level.x, -0.9, level.z).normalize();
            let horizon = Studio::backdrop(level, sun(), scale);
            for dir in [below, deep] {
                let seen = Studio::backdrop(dir, sun(), scale);
                assert!(
                    (seen - horizon).length() < 1e-4 * horizon.length(),
                    "{seen:?}"
                );
            }
        }
    }

    #[test]
    fn the_haze_is_the_backdrop_and_stays_off_the_model() {
        let studio = studio();
        let (diagonal, distance) = (17.5, 17.5 * crate::viewer::GALLERY_FRAMING);
        let fog = studio.haze_fog(sun(), diagonal, distance);
        // Away from the sun the fog is its base colour alone: the backdrop's
        // horizon radiance, through the skybox's brightness and exposure.
        let exposure = Exposure { ev100: EV100 }.exposure();
        let away = Vec3::new(-sun().x, 0.0, -sun().z).normalize();
        let horizon =
            Studio::backdrop(away, sun(), Studio::sky_scale(sun())) * studio.sky_lux * exposure;
        let base = fog.color.to_linear();
        let base = Vec3::new(base.red, base.green, base.blue);
        assert!(
            (base - horizon).length() < 1e-3 * horizon.length(),
            "{base:?} {horizon:?}"
        );
        let FogFalloff::Linear { start, end } = fog.falloff else {
            panic!("linear haze")
        };
        // Nothing of the model is further than half its diagonal from its
        // centre, and the plane's nearest edge is its half-width less the
        // camera's distance away.
        assert!(start > distance + 0.5 * diagonal, "{start}");
        let edge = diagonal * 3.0 * GROUND_REACH * 0.5 - distance;
        assert!(end < edge, "{end} against an edge at {edge}");
    }

    #[test]
    fn the_shadows_reach_a_city_seen_from_far_off() {
        // A house keeps the viewer's cascades; a city whose camera stands
        // past the viewer's 600 m gets cascades that cover it.
        assert!(shadow_reach(17.5, 24.5).is_none());
        assert!(shadow_reach(6.3, 8.9).is_none());
        let diagonal = 508.4;
        let distance = diagonal * crate::viewer::GALLERY_FRAMING;
        let city = shadow_reach(diagonal, distance).expect("city cascades");
        assert!(city.maximum_distance > distance + 0.5 * diagonal);
        assert!(city.first_cascade_far_bound < distance - 0.5 * diagonal);
    }

    #[test]
    fn the_cubemap_is_a_six_face_hdr_cube() {
        let image = studio().cubemap(sun());
        assert_eq!(image.texture_descriptor.size.depth_or_array_layers, 6);
        assert_eq!(image.texture_descriptor.format, TextureFormat::Rgba16Float);
        assert_eq!(
            image.data.as_ref().map(Vec::len),
            Some((SIDE * SIDE * 6 * 8) as usize)
        );
    }
}
