//! Procedural atmosphere, real-time WGSL sky dome, valley mist, and dynamic HDR
//! sky cubemap lighting.
//!
//! Outdoor architecture, water and weathered stone read their form from the sky
//! dome above them: Rayleigh blue zenith light cools upward-facing slate, warm
//! optical air-mass reddening at low solar elevations turns limestone and river
//! mist golden, and storm clouds diffuse harsh shadows while darkening water
//! reflections.
//!
//! This module unifies all four outdoor lighting channels around one declarative
//! [`AshlarAtmosphere`] resource and [`AtmospherePlugin`]:
//! - **Real-time WGSL Sky Dome** ([`AshlarSkyDome`] + [`AshlarSkyMaterial`]):
//!   rendered directly onto the reversed-Z far plane (`clip.z = 0.0`,
//!   `depth_write_enabled = false` in every pass; in the prepass it writes
//!   only the sky's motion, for a temporal filter, and it casts nothing), in
//!   the scene's light, so it follows the camera's exposure as the lit
//!   surfaces under it do (its palette is written for Bevy's default), with
//!   Rayleigh + Henyey-Greenstein Mie scattering, limb-darkened solar/lunar
//!   discs, a Planck-tinted nocturnal starfield, and wind-drifted clouds that
//!   thicken automatically with [`AshlarWetness`].
//! - **Key & Sky-Fill Directional Lights** ([`AtmosphereKeyLight`],
//!   [`AtmosphereFillLight`]): synchronized solar/lunar direction, Kasten-Young
//!   optical air-mass colour shift, and storm-cloud direct attenuation.
//! - **Dynamic HDR IBL Cubemap** ([`sky_environment_cubemap_from`]): 64×64×6
//!   `Rgba16Float` cubemap regenerated only when quantized atmospheric state
//!   changes, keeping water, puddle and metallic GGX reflections matched to the
//!   live sky dome.
//! - **Horizon-Matched Valley Mist** ([`AtmosphereCamera`] + [`DistanceFog`]):
//!   exponential-squared aerial perspective (`FogFalloff::ExponentialSquared`)
//!   preserving foreground micro-detail while melting distant terrain chunks
//!   seamlessly into the directional solar/lunar horizon glow.

use bevy::{
    asset::{Assets, RenderAssetUsages, uuid::Uuid},
    camera::visibility::NoFrustumCulling,
    light::{
        DirectionalLight, GeneratedEnvironmentMapLight, NotShadowCaster, NotShadowReceiver,
        SimulationLightSystems,
        cascade::{Cascade, Cascades},
    },
    mesh::{Mesh, Mesh3d, MeshVertexBufferLayoutRef},
    pbr::{
        DistanceFog, FogFalloff, Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin,
        MeshMaterial3d,
    },
    prelude::*,
    render::render_resource::{
        AsBindGroup, CompareFunction, Extent3d, RenderPipelineDescriptor, ShaderType,
        SpecializedMeshPipelineError, TextureDimension, TextureFormat, TextureViewDescriptor,
        TextureViewDimension,
    },
    shader::{Shader, ShaderRef},
};

use crate::anti_tiling::{AshlarWetness, AshlarWind};

mod soft_shadows;

pub use soft_shadows::{
    AshlarSoftShadow, AshlarSoftShadowPlugin, SHADOW_BLOCKER_PATCH, SUN_PCSS_CALL_PATCH,
    SUN_PCSS_FUNCTION_PATCH, SUN_PCSS_IMPORT_PATCH, SUN_PENUMBRA, SUN_SEARCH_METRES,
};

/// Edge resolution of each cubemap face, in texels.
const CUBEMAP_SIDE: u32 = 64;

/// Default daytime environment intensity, in lux, before sky luminance.
pub const DAY_ENVIRONMENT_INTENSITY: f32 = 1_750.0;

/// Default nighttime environment intensity, in lux, before sky luminance.
pub const NIGHT_ENVIRONMENT_INTENSITY: f32 = 150.0;

/// Default hero sun azimuth (radians in XZ), aligned with `(-10, 18, -14)`.
pub const DEFAULT_SUN_AZIMUTH: f32 = -2.191_045_8;

/// Default hero sun elevation (radians above horizon, `~46.3°`), aligned with `(-10, 18, -14)`.
pub const DEFAULT_SUN_ELEVATION: f32 = 0.808_005_3;

/// Fixed UUID under which `sky.wesl` is registered.
const SKY_SHADER_UUID: Uuid = Uuid::from_u128(0x7d4c_91e2_38a5_4b16_8f20_5c9e_1a74_63b8);

/// Weak handle to the embedded `sky.wesl` shader.
#[must_use]
pub fn sky_shader_handle() -> Handle<Shader> {
    Handle::Uuid(SKY_SHADER_UUID, std::marker::PhantomData)
}

/// Embedded WGSL source for [`AshlarSkyMaterial`].
pub const SKY_WESL: &str = include_str!("sky.wesl");

/// Scene-wide atmosphere, solar/lunar position, cloud cover and valley mist.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct AshlarAtmosphere {
    /// Solar azimuth angle in the horizontal XZ plane, in radians.
    pub sun_azimuth: f32,
    /// Solar elevation angle above the horizon, in radians (`< -0.035` enters night).
    pub sun_elevation: f32,
    /// Baseline cloud deck coverage in `[0.0, 1.0]` (automatically thickened by [`AshlarWetness`]).
    pub cloud_coverage: f32,
    /// Horizon Rayleigh/Mie turbidity and golden-hour glow width in `[0.0, 1.0]`.
    pub haze: f32,
    /// Exponential-squared valley mist density (`1 / metres`, typically `0.0..=0.015`).
    pub mist_density: f32,
    /// Nocturnal starfield brightness multiplier (`0.0` disables stars).
    pub star_intensity: f32,
}

impl Default for AshlarAtmosphere {
    fn default() -> Self {
        Self::day()
    }
}

impl AshlarAtmosphere {
    /// Clear hero midday sun (`~46.3°` elevation along `(-10, 18, -14)`), crisp
    /// Rayleigh cobalt sky, fair-weather cumulus wisps, and light aerial perspective.
    #[must_use]
    pub const fn day() -> Self {
        Self {
            sun_azimuth: DEFAULT_SUN_AZIMUTH,
            sun_elevation: DEFAULT_SUN_ELEVATION,
            cloud_coverage: 0.22,
            haze: 0.24,
            mist_density: 0.0018,
            star_intensity: 1.0,
        }
    }

    /// Low-angle (`~8.0°`) sunset golden hour: warm optical air-mass reddening,
    /// coral-gold horizon glow, backlit clouds, and warm valley mist.
    #[must_use]
    pub const fn golden_hour_sunset() -> Self {
        Self {
            sun_azimuth: -2.42,
            sun_elevation: 0.140,
            cloud_coverage: 0.30,
            haze: 0.56,
            mist_density: 0.0038,
            star_intensity: 1.0,
        }
    }

    /// Crisp rose-amber morning golden hour (`~10.5°` sun from the east-southeast)
    /// with cool river-valley mist.
    #[must_use]
    pub const fn golden_hour_morning() -> Self {
        Self {
            sun_azimuth: 0.72,
            sun_elevation: 0.183,
            cloud_coverage: 0.24,
            haze: 0.46,
            mist_density: 0.0044,
            star_intensity: 1.0,
        }
    }

    /// Moody overcast storm sky with diffused directional sunlight and misty air.
    #[must_use]
    pub const fn overcast_storm() -> Self {
        Self {
            sun_azimuth: DEFAULT_SUN_AZIMUTH,
            sun_elevation: 0.58,
            cloud_coverage: 0.88,
            haze: 0.65,
            mist_density: 0.0046,
            star_intensity: 0.0,
        }
    }

    /// Deep nocturnal indigo sky, crisp silver moon, twinkling Planck-tinted
    /// starfield, and cool moonlight fill.
    #[must_use]
    pub const fn night() -> Self {
        Self {
            // Sun well below horizon; moon rises along the hero (-10, 18, -14) key vector.
            sun_azimuth: DEFAULT_SUN_AZIMUTH,
            sun_elevation: -0.808_005_3,
            cloud_coverage: 0.14,
            haze: 0.20,
            mist_density: 0.0020,
            star_intensity: 1.0,
        }
    }

    /// Override solar elevation in degrees (`-85.0..=85.0`).
    #[must_use]
    pub fn with_elevation_deg(mut self, degrees: f32) -> Self {
        self.sun_elevation = degrees.clamp(-85.0, 85.0).to_radians();
        self
    }

    /// Override solar azimuth in degrees.
    #[must_use]
    pub fn with_azimuth_deg(mut self, degrees: f32) -> Self {
        self.sun_azimuth = degrees.to_radians();
        self
    }

    /// Override valley mist intensity using a normalized `[0.0, 1.0]` artistic dial.
    #[must_use]
    pub fn with_mist(mut self, mist: f32) -> Self {
        let t = mist.clamp(0.0, 1.0);
        self.mist_density = t * t * 0.012 + t * 0.0025;
        self
    }

    /// Whether the sun has dropped below civil twilight into moonlight (`sun_elevation < -2°`).
    #[must_use]
    pub fn is_night(&self) -> bool {
        self.sun_elevation < -0.035
    }

    /// Unit world-space vector pointing *toward* the sun.
    #[must_use]
    pub fn sun_direction(&self) -> Vec3 {
        let (sin_e, cos_e) = self.sun_elevation.sin_cos();
        let (sin_a, cos_a) = self.sun_azimuth.sin_cos();
        Vec3::new(cos_e * cos_a, sin_e, cos_e * sin_a).normalize_or_zero()
    }

    /// Unit world-space vector pointing *toward* the active key body (sun by day, moon by night).
    #[must_use]
    pub fn active_body_direction(&self) -> Vec3 {
        if self.is_night() {
            let elev = self.sun_elevation.abs().clamp(0.28, 1.25);
            let (sin_e, cos_e) = elev.sin_cos();
            let (sin_a, cos_a) = self.sun_azimuth.sin_cos();
            Vec3::new(cos_e * cos_a, sin_e, cos_e * sin_a).normalize_or_zero()
        } else {
            let dir = self.sun_direction();
            Vec3::new(dir.x, dir.y.max(0.02), dir.z).normalize_or_zero()
        }
    }

    /// Effective cloud deck coverage `[0.0, 1.0]` combining baseline clouds with [`AshlarWetness`].
    #[must_use]
    pub fn effective_overcast(&self, wetness: Option<AshlarWetness>) -> f32 {
        let weather_clouds = wetness.map_or(0.0, |w| {
            (w.wetness * 0.68 + w.rain_intensity * 0.28).clamp(0.0, 0.95)
        });
        self.cloud_coverage.max(weather_clouds).clamp(0.0, 1.0)
    }

    /// Effective exponential-squared fog density (`1 / metres`), thickened slightly during rain.
    #[must_use]
    pub fn effective_mist_density(&self, wetness: Option<AshlarWetness>) -> f32 {
        let rain_boost = wetness.map_or(0.0, |w| w.rain_intensity * 0.0022 + w.wetness * 0.0008);
        (self.mist_density.max(0.0) + rain_boost).clamp(0.0, 0.025)
    }

    /// The sun's or moon's illuminance, lux, that `AtmospherePlugin` gives an
    /// `AtmosphereKeyLight` with no `fixed_illuminance`.
    ///
    /// A game that wants the key a little different from the sky's own curve,
    /// a storm that takes more of it say, sets `fixed_illuminance` from this
    /// times its own factor, and the key keeps following the hour.
    #[must_use]
    pub fn key_illuminance(&self, wetness: Option<AshlarWetness>) -> f32 {
        SkyPalette::evaluate(self, wetness).key_lux
    }

    /// The environment map's intensity, lux, that `AtmospherePlugin` gives an
    /// `AtmosphereCamera` with no `fixed_ibl_intensity`.
    ///
    /// The same use as [`Self::key_illuminance`]: a game that raises or
    /// lowers the sky's light sets `fixed_ibl_intensity` from this.
    #[must_use]
    pub fn environment_illuminance(&self, wetness: Option<AshlarWetness>) -> f32 {
        SkyPalette::evaluate(self, wetness).ibl_lux
    }
}

/// How high the cloud deck stands for [`AshlarCloudDrift::Steady`], metres:
/// the base of fair-weather cumulus. The dome has no real height; this is
/// what turns a speed in metres a second into how fast the deck slides.
pub const CLOUD_DECK_METRES: f32 = 2_000.0;

/// How far the dome's cloud pattern slides for a metre at the deck: the dome
/// lays its clouds at `0.72` units of pattern for every unit of the ray's
/// run over its rise.
const CLOUD_UNITS_A_METRE: f32 = 0.72 / CLOUD_DECK_METRES;

/// How the sky dome's cloud deck drifts. A resource; with none the clouds
/// drift with the wind, [`AshlarCloudDrift::Wind`].
///
/// The wind a game sets in [`AshlarWind`] is the sway of a twig, a few
/// centimetres, and the deck drifting with it moves at about
/// `0.008 + 0.45 × strength` units a second: a breeze for the trees is a gale
/// aloft. A game that wants its plants to sway and its clouds to sail slowly
/// says so with [`AshlarCloudDrift::Steady`].
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub enum AshlarCloudDrift {
    /// Along [`AshlarWind::direction`], faster the stronger the wind, and
    /// not at all with no wind or no [`AshlarWind`].
    #[default]
    Wind,
    /// Along `direction` in the XZ plane at `metres_per_second` at a deck
    /// [`CLOUD_DECK_METRES`] up, whatever the wind. Fair-weather cumulus
    /// sails at about 5 to 15 m/s; zero holds the deck still.
    Steady {
        /// Which way the deck drifts; a zero vector holds it still.
        direction: Vec2,
        /// How fast, metres a second at the deck.
        metres_per_second: f32,
    },
}

impl AshlarCloudDrift {
    /// A deck that does not move.
    pub const STILL: Self = Self::Steady {
        direction: Vec2::X,
        metres_per_second: 0.0,
    };

    /// A deck drifting along `direction` at `metres_per_second`.
    #[must_use]
    pub const fn steady(direction: Vec2, metres_per_second: f32) -> Self {
        Self::Steady {
            direction,
            metres_per_second,
        }
    }

    /// How far the dome's cloud pattern slides a second, in its own units,
    /// under `wind`.
    #[must_use]
    pub fn velocity(self, wind: Option<&AshlarWind>) -> Vec2 {
        match self {
            Self::Wind => {
                let Some(wind) = wind else {
                    return Vec2::ZERO;
                };
                let strength = wind.strength.max(0.0);
                // No wind leaves the deck where it is, so a still stays a still.
                if strength <= 1e-5 {
                    return Vec2::ZERO;
                }
                let direction = wind
                    .direction
                    .try_normalize()
                    .unwrap_or(Vec2::new(0.85, 0.52));
                direction * (0.008 + strength * 0.45)
            }
            Self::Steady {
                direction,
                metres_per_second,
            } => direction.normalize_or_zero() * (metres_per_second.max(0.0) * CLOUD_UNITS_A_METRE),
        }
    }
}

/// Precomputed linear HDR sky palette derived from [`AshlarAtmosphere`], shared
/// between CPU cubemap generation, [`DistanceFog`] matching, and [`AshlarSkyUniform`].
#[derive(Clone, Copy, Debug)]
struct SkyPalette {
    sun_dir: Vec3,
    body_dir: Vec3,
    zenith: Vec3,
    horizon: Vec3,
    solar_glow: Vec3,
    body_tint: Vec3,
    overcast: f32,
    haze: f32,
    golden_t: f32,
    night_t: f32,
    key_lux: f32,
    key_srgb: [f32; 3],
    fill_lux: f32,
    fill_srgb: [f32; 3],
    ibl_lux: f32,
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The sky's glow toward the sun, from the pale blue-white of a high sun at
/// `golden_t` 0 to the orange of one on the horizon at 1, by way of gold.
///
/// Straight from blue-white to orange, green falls more slowly than blue and
/// red rises: a third of the way the two are level under a high red, and the
/// sky toward a sun some fifteen degrees up was mauve. Through gold, blue goes
/// first, as it goes from the light of a lowering sun.
fn golden_glow(golden_t: f32) -> Vec3 {
    const HIGH: Vec3 = Vec3::new(0.62, 0.72, 0.88);
    const GOLD: Vec3 = Vec3::new(1.0, 0.80, 0.52);
    const SET: Vec3 = Vec3::new(1.24, 0.54, 0.20);
    let t = golden_t.clamp(0.0, 1.0);
    if t < 0.5 {
        HIGH.lerp(GOLD, t * 2.0)
    } else {
        GOLD.lerp(SET, t * 2.0 - 1.0)
    }
}

impl SkyPalette {
    fn evaluate(atmo: &AshlarAtmosphere, wetness: Option<AshlarWetness>) -> Self {
        let sun_dir = atmo.sun_direction();
        let body_dir = atmo.active_body_direction();
        let overcast = atmo.effective_overcast(wetness);
        let haze = atmo.haze.clamp(0.0, 1.0);
        let sin_h = sun_dir.y;

        let day_t = smoothstep(-0.09, 0.06, sin_h);
        let night_t = 1.0 - day_t;
        let golden_t = smoothstep(0.44, 0.07, sin_h) * smoothstep(-0.08, 0.01, sin_h);

        // Kasten-Young inspired optical air-mass selective Rayleigh transmittance.
        let clamped_sin = sin_h.max(0.025);
        let air_mass = (1.0 / (clamped_sin + 0.15 * (clamped_sin * 57.3 + 3.885).powf(-1.253)))
            .clamp(1.0, 12.5);
        let excess_mass = (air_mass - 1.35).max(0.0);
        let sun_transmittance = Vec3::new(
            (-excess_mass * 0.032).exp(),
            (-excess_mass * 0.115).exp(),
            (-excess_mass * 0.285).exp(),
        );

        let clear_day_zenith =
            Vec3::new(0.095, 0.255, 0.70).lerp(Vec3::new(0.052, 0.125, 0.36), golden_t * 0.82);
        let storm_day_zenith = Vec3::new(0.155, 0.180, 0.218)
            * Vec3::ONE.lerp(Vec3::new(0.95, 0.76, 0.68), golden_t * 0.55);
        let day_zenith = clear_day_zenith.lerp(storm_day_zenith, overcast);
        let night_zenith =
            Vec3::new(0.009, 0.015, 0.038).lerp(Vec3::new(0.018, 0.024, 0.042), overcast);
        let zenith = night_zenith.lerp(day_zenith, day_t);

        let clear_day_horizon =
            Vec3::new(0.46, 0.61, 0.82).lerp(Vec3::new(0.32, 0.24, 0.35), golden_t * 0.85);
        let storm_day_horizon = Vec3::new(0.23, 0.26, 0.30)
            * Vec3::ONE.lerp(Vec3::new(1.05, 0.78, 0.64), golden_t * 0.60);
        let day_horizon = clear_day_horizon.lerp(storm_day_horizon, overcast);
        let night_horizon =
            Vec3::new(0.026, 0.038, 0.072).lerp(Vec3::new(0.022, 0.028, 0.046), overcast);
        let horizon = night_horizon.lerp(day_horizon, day_t);

        let clear_solar_glow = golden_glow(golden_t);
        let day_solar_glow = clear_solar_glow.lerp(storm_day_horizon * 1.18, overcast * 0.82);
        let night_solar_glow = Vec3::new(0.042, 0.058, 0.105).lerp(night_horizon, overcast * 0.75);
        let solar_glow = night_solar_glow.lerp(day_solar_glow, day_t);

        let sun_body_tint = sun_transmittance * Vec3::new(1.12, 1.05, 0.96);
        let moon_body_tint = Vec3::new(0.55, 0.68, 0.98);
        let body_tint = moon_body_tint.lerp(sun_body_tint, day_t);

        // Synchronized directional key & diffuse sky fill lights.
        let sun_elev_gain = smoothstep(-0.02, 0.38, sin_h);
        let cloud_key_atten = 1.0 - overcast * 0.66;
        let day_key_lux = (3_200.0 + 10_800.0 * sun_elev_gain) * cloud_key_atten;
        let key_lux = 600.0 * night_t + day_key_lux * day_t;

        let day_key_srgb = [
            1.0,
            (0.68 + 0.32 * sun_transmittance.y).clamp(0.55, 1.0),
            (0.42 + 0.58 * sun_transmittance.z).clamp(0.32, 1.0),
        ];
        let moon_key_srgb = [0.62, 0.72, 1.0];
        let key_srgb = [
            moon_key_srgb[0] * night_t + day_key_srgb[0] * day_t,
            moon_key_srgb[1] * night_t + day_key_srgb[1] * day_t,
            moon_key_srgb[2] * night_t + day_key_srgb[2] * day_t,
        ];

        let day_fill_lux = 2_500.0 * (0.55 + 0.45 * sun_elev_gain) * (1.0 + overcast * 0.32);
        let fill_lux = (600.0 * 0.12) * night_t + day_fill_lux * day_t;
        let day_fill_srgb = if golden_t > 0.01 {
            [
                0.65 + 0.14 * golden_t,
                0.78 - 0.12 * golden_t,
                1.0 - 0.10 * golden_t,
            ]
        } else {
            [0.65, 0.78, 1.0]
        };
        let night_fill_srgb = [0.40, 0.45, 0.75];
        let fill_srgb = [
            night_fill_srgb[0] * night_t + day_fill_srgb[0] * day_t,
            night_fill_srgb[1] * night_t + day_fill_srgb[1] * day_t,
            night_fill_srgb[2] * night_t + day_fill_srgb[2] * day_t,
        ];

        let day_ibl =
            DAY_ENVIRONMENT_INTENSITY * (0.58 + 0.42 * sun_elev_gain) * (1.0 - overcast * 0.22);
        let ibl_lux = NIGHT_ENVIRONMENT_INTENSITY * night_t + day_ibl * day_t;

        Self {
            sun_dir,
            body_dir,
            zenith,
            horizon,
            solar_glow,
            body_tint,
            overcast,
            haze,
            golden_t,
            night_t,
            key_lux,
            key_srgb,
            fill_lux,
            fill_srgb,
            ibl_lux,
        }
    }

    /// Evaluate linear HDR sky/ground cubemap radiance along unit direction `dir`
    /// so GGX water, puddle and metallic reflections match `sky.wesl`.
    fn cubemap_radiance(&self, dir: Vec3) -> [f32; 3] {
        let dir_xz = Vec2::new(dir.x, dir.z);
        let sun_xz = Vec2::new(self.sun_dir.x, self.sun_dir.z);
        let sun_azim = if dir_xz.length_squared() > 1e-8 && sun_xz.length_squared() > 1e-8 {
            (dir_xz.normalize().dot(sun_xz.normalize()) * 0.5 + 0.5).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let azim_lobe = sun_azim.powf(2.8 - 1.2 * self.haze);
        let horizon_rgb = self.horizon.lerp(self.solar_glow, azim_lobe);

        if dir.y >= 0.0 {
            let horizon_exp = 3.5 - 1.5 * (self.haze + self.overcast * 0.35).clamp(0.0, 1.0);
            let horizon_band = (1.0 - dir.y.clamp(0.0, 1.0)).powf(horizon_exp);
            // Cubemap brightness is scaled by ~1.9 so `DAY_ENVIRONMENT_INTENSITY` (1750 lux)
            // matches the existing PBR irradiance energy calibration across all scenes.
            let mut sky = self.zenith.lerp(horizon_rgb, horizon_band) * 1.85;
            let cos_body = dir.dot(self.body_dir).max(0.0);
            let clear = 1.0 - self.overcast * 0.88;
            let aureole =
                self.body_tint * cos_body.powi(12) * (0.42 + 0.35 * self.golden_t) * clear;
            let disc_power = if self.night_t > 0.65 { 0.85 } else { 4.8 };
            let disc = self.body_tint * cos_body.powi(96) * disc_power * clear;
            sky += aureole + disc;
            sky.to_array()
        } else {
            let nadir_t = (-dir.y).clamp(0.0, 1.0).sqrt();
            let bounce_top = horizon_rgb * 0.95;
            let earth_bounce = if self.night_t > 0.5 {
                Vec3::new(0.025, 0.030, 0.045)
            } else {
                Vec3::new(0.19, 0.18, 0.165)
                    * Vec3::ONE.lerp(Vec3::new(1.05, 0.82, 0.62), self.golden_t * 0.65)
                    * (1.0 - self.overcast * 0.38)
            };
            bounce_top.lerp(earth_bounce, nadir_t).to_array()
        }
    }
}

/// GPU uniform block bound onto [`AshlarSkyMaterial`].
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct AshlarSkyUniform {
    /// `xyz` = unit sun direction, `w` = solar elevation in radians.
    pub sun_dir: Vec4,
    /// `xyz` = active directional light body (sun or moon), `w` = effective overcast `[0..1]`.
    pub body_dir: Vec4,
    /// `xyz` = linear HDR zenith colour, `w` = haze `[0..1]`.
    pub zenith: Vec4,
    /// `xyz` = linear HDR anti-solar horizon colour, `w` = golden-hour weight `[0..1]`.
    pub horizon: Vec4,
    /// `xyz` = linear HDR solar-azimuth horizon glow, `w` = night weight `[0..1]`.
    pub solar_glow: Vec4,
    /// `xyz` = solar/lunar disc & Mie tint, `w` = star intensity.
    pub body_tint: Vec4,
    /// `xy` = wind-scrolled cloud UV offset, `z` = elapsed time (s), `w` = baseline cloud coverage.
    pub clouds: Vec4,
}

impl AshlarSkyUniform {
    fn from_atmosphere(
        atmo: &AshlarAtmosphere,
        palette: &SkyPalette,
        cloud_offset: Vec2,
        time_s: f32,
    ) -> Self {
        Self {
            sun_dir: palette.sun_dir.extend(atmo.sun_elevation),
            body_dir: palette.body_dir.extend(palette.overcast),
            zenith: palette.zenith.extend(palette.haze),
            horizon: palette.horizon.extend(palette.golden_t),
            solar_glow: palette.solar_glow.extend(palette.night_t),
            body_tint: palette.body_tint.extend(atmo.star_intensity.max(0.0)),
            clouds: Vec4::new(
                cloud_offset.x,
                cloud_offset.y,
                time_s,
                atmo.cloud_coverage.clamp(0.0, 1.0),
            ),
        }
    }
}

/// Unlit reversed-Z far-plane procedural sky material backed by `sky.wesl`.
#[derive(Asset, AsBindGroup, Clone, Debug, Default, TypePath)]
pub struct AshlarSkyMaterial {
    /// Atmospheric scattering, solar/lunar disc, starfield, and cloud state.
    #[uniform(0)]
    pub uniform: AshlarSkyUniform,
}

impl AshlarSkyMaterial {
    /// Build a sky material initialized directly from `atmosphere` (so Frame 0
    /// draws the exact sky even before `Update` runs).
    #[must_use]
    pub fn from_atmosphere(atmosphere: &AshlarAtmosphere) -> Self {
        let palette = SkyPalette::evaluate(atmosphere, None);
        Self {
            uniform: AshlarSkyUniform::from_atmosphere(atmosphere, &palette, Vec2::ZERO, 0.0),
        }
    }
}

impl Material for AshlarSkyMaterial {
    fn vertex_shader() -> ShaderRef {
        sky_shader_handle().into()
    }

    fn fragment_shader() -> ShaderRef {
        sky_shader_handle().into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Opaque
    }

    fn enable_prepass() -> bool {
        // The dome is in the prepass for its motion vectors alone: it writes
        // no depth (see `specialize`), so `WaterProfile`'s `prepass_depth` and
        // `ScreenSpaceAmbientOcclusion` still see an infinite sky, and a
        // temporal filter takes the sky's history from where the sky was.
        true
    }

    fn prepass_vertex_shader() -> ShaderRef {
        sky_shader_handle().into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        sky_shader_handle().into()
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        specialize_dome(descriptor);
        Ok(())
    }
}

/// Both faces, and no depth written in any pass the dome is drawn in, the
/// prepass included: Bevy's prepass specializer calls the material's own
/// `specialize` after its own, so this reaches the prepass pipeline too.
fn specialize_dome(descriptor: &mut RenderPipelineDescriptor) {
    descriptor.primitive.cull_mode = None;
    if let Some(depth_stencil) = descriptor.depth_stencil.as_mut() {
        depth_stencil.depth_write_enabled = Some(false);
        depth_stencil.depth_compare = Some(CompareFunction::GreaterEqual);
    }
}

/// Marker component placed on the procedural sky dome entity.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarSkyDome;

/// Spawn-ready bundle for an [`AshlarSkyDome`] rendered at the infinite horizon.
#[must_use]
pub fn sky_dome_bundle(
    meshes: &mut Assets<Mesh>,
    sky_materials: &mut Assets<AshlarSkyMaterial>,
    atmosphere: &AshlarAtmosphere,
) -> impl Bundle {
    let sphere = meshes.add(Sphere::new(500.0).mesh().uv(48, 24));
    let mat = sky_materials.add(AshlarSkyMaterial::from_atmosphere(atmosphere));
    (
        Name::new("ashlar:sky_dome"),
        AshlarSkyDome,
        Mesh3d(sphere),
        MeshMaterial3d(mat),
        Transform::default(),
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
    )
}

/// Marker on the primary sun/moon [`DirectionalLight`] driven by [`AtmospherePlugin`].
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AtmosphereKeyLight {
    /// Optional explicit lux override (e.g. CLI `--key`); `None` uses physical solar/lunar curve.
    pub fixed_illuminance: Option<f32>,
}

/// How far a camera goes before the shadow grid of an [`AtmosphereKeyLight`]
/// is anchored afresh, metres.
pub const SHADOW_ANCHOR_METRES: f32 = 16.0;

/// The world point the shadow grid of a camera at `camera` is anchored to:
/// the camera's place rounded to [`SHADOW_ANCHOR_METRES`].
#[must_use]
pub fn shadow_anchor(camera: Vec3) -> Vec3 {
    (camera / SHADOW_ANCHOR_METRES).round() * SHADOW_ANCHOR_METRES
}

/// `cascade` with its texel grid laid out from `anchor` and not from the
/// world's origin. It covers the same ground, moved by under a texel.
///
/// Bevy snaps a cascade to whole texels in the light's own frame, which turns
/// about the world's origin. A sun that moves a hair therefore slides the
/// grid by that angle times the distance to the origin: centimetres a frame
/// a few hundred metres out, which is a texel, and every fine shadow is drawn
/// anew each frame and boils. Laid out from a point near the camera the grid
/// slides by that angle times a few metres, and the shadows only move as the
/// sun does.
#[must_use]
pub fn anchored_cascade(cascade: &Cascade, anchor: Vec3) -> Cascade {
    let texel = cascade.texel_size;
    if texel <= 0.0 || !texel.is_finite() {
        return cascade.clone();
    }
    let world_from_light = Mat4::from_cols(
        cascade.world_from_cascade.x_axis,
        cascade.world_from_cascade.y_axis,
        cascade.world_from_cascade.z_axis,
        Vec4::W,
    );
    let light_from_world = world_from_light.transpose();
    let centre = light_from_world.transform_point3(cascade.world_from_cascade.w_axis.truncate());
    let anchor = light_from_world.transform_point3(anchor);
    let snap = |c: f32, a: f32| ((c - a) / texel).round() * texel + a;
    let centre = Vec3::new(snap(centre.x, anchor.x), snap(centre.y, anchor.y), centre.z);
    let cascade_from_world = Mat4::from_cols(
        light_from_world.x_axis,
        light_from_world.y_axis,
        light_from_world.z_axis,
        (-centre).extend(1.0),
    );
    let world_from_cascade = Mat4::from_cols(
        world_from_light.x_axis,
        world_from_light.y_axis,
        world_from_light.z_axis,
        world_from_light * centre.extend(1.0),
    );
    Cascade {
        world_from_cascade,
        clip_from_cascade: cascade.clip_from_cascade,
        clip_from_world: cascade.clip_from_cascade * cascade_from_world,
        texel_size: texel,
    }
}

/// Lay the shadow grid of every [`AtmosphereKeyLight`] out from a point near
/// each camera; see [`anchored_cascade`].
fn anchor_key_light_cascades(
    views: Query<&GlobalTransform, With<Camera>>,
    mut lights: Query<&mut Cascades, With<AtmosphereKeyLight>>,
) {
    for mut cascades in &mut lights {
        for (view, cascades) in &mut cascades.cascades {
            let Ok(camera) = views.get(*view) else {
                continue;
            };
            let anchor = shadow_anchor(camera.translation());
            for cascade in cascades {
                *cascade = anchored_cascade(cascade, anchor);
            }
        }
    }
}

/// Marker on the opposing sky-bounce [`DirectionalLight`] driven by [`AtmospherePlugin`].
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AtmosphereFillLight {
    /// Optional explicit lux override; `None` tracks diffuse sky irradiance & storm cover.
    pub fixed_illuminance: Option<f32>,
}

/// Marker on a `Camera3d` whose [`DistanceFog`] and [`GeneratedEnvironmentMapLight`]
/// follow [`AshlarAtmosphere`].
#[derive(Component, Clone, Copy, Debug)]
pub struct AtmosphereCamera {
    /// Optional explicit IBL intensity override in lux (e.g. CLI `--ambient`); `None` uses atmosphere curve.
    pub fixed_ibl_intensity: Option<f32>,
    /// Update [`DistanceFog`] on this camera to match the horizon haze and mist density.
    pub sync_fog: bool,
}

impl Default for AtmosphereCamera {
    fn default() -> Self {
        Self {
            fixed_ibl_intensity: None,
            sync_fog: true,
        }
    }
}

/// Build a horizon-matched [`DistanceFog`] component directly from `atmosphere`.
#[must_use]
pub fn atmosphere_distance_fog(
    atmosphere: &AshlarAtmosphere,
    wetness: Option<AshlarWetness>,
) -> DistanceFog {
    let palette = SkyPalette::evaluate(atmosphere, wetness);
    let density = atmosphere.effective_mist_density(wetness);
    let base_fog = palette.horizon.lerp(palette.solar_glow, 0.25);
    let inscatter = (palette.solar_glow - base_fog).max(Vec3::ZERO)
        * (1.0 - palette.overcast * 0.75)
        * (1.0 - palette.night_t * 0.65);
    DistanceFog {
        color: Color::linear_rgb(base_fog.x, base_fog.y, base_fog.z),
        directional_light_color: Color::linear_rgb(inscatter.x, inscatter.y, inscatter.z),
        directional_light_exponent: 12.0,
        falloff: FogFalloff::ExponentialSquared { density },
    }
}

/// Internal quantized state so the 64×64×6 HDR cubemap is only regenerated when
/// solar angles or overcast actually move, plus continuous cloud wind phase.
#[derive(Resource, Default)]
struct AtmosphereSyncState {
    last_cubemap_key: Option<(i32, i32, i32, i32)>,
    cloud_offset: Vec2,
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "bounded atmosphere parameters quantized into integer cache keys"
)]
fn cubemap_cache_key(atmo: &AshlarAtmosphere, overcast: f32) -> (i32, i32, i32, i32) {
    (
        (atmo.sun_azimuth * 60.0).round() as i32,
        (atmo.sun_elevation * 90.0).round() as i32,
        (overcast * 50.0).round() as i32,
        (atmo.haze * 50.0).round() as i32,
    )
}

/// The clock the sky's stars twinkle by: `elapsed` where `sky.wesl` draws stars,
/// and zero where it draws none, which is the only place it reads the clock.
///
/// The thresholds are the shader's: stars only past a night of 0.01 and a star
/// intensity of 0.001, and none under a full overcast. A sky uniform that
/// changes is a material rewritten and prepared again on the GPU, and a clock
/// that ticks where no star shows would do that every frame for no visible
/// change.
fn stars_clock(night_t: f32, star_intensity: f32, overcast: f32, elapsed: f32) -> f32 {
    let drawn =
        night_t.clamp(0.0, 1.0) > 0.01 && star_intensity > 0.001 && overcast.clamp(0.0, 1.0) < 1.0;
    if drawn { elapsed } else { 0.0 }
}

#[expect(
    clippy::too_many_arguments,
    reason = "synchronizes sky dome material, directional lights, camera fog, and quantized IBL cubemap"
)]
fn sync_atmosphere(
    atmosphere: Option<Res<AshlarAtmosphere>>,
    wetness: Option<Res<AshlarWetness>>,
    (wind, drift): (Option<Res<AshlarWind>>, Option<Res<AshlarCloudDrift>>),
    (time, clock): (Option<Res<Time>>, Option<Res<crate::clock::AshlarClock>>),
    mut state: ResMut<AtmosphereSyncState>,
    sky_domes: Query<&MeshMaterial3d<AshlarSkyMaterial>, With<AshlarSkyDome>>,
    mut sky_materials: Option<ResMut<Assets<AshlarSkyMaterial>>>,
    mut images: Option<ResMut<Assets<Image>>>,
    mut key_lights: Query<
        (&AtmosphereKeyLight, &mut DirectionalLight, &mut Transform),
        Without<AtmosphereFillLight>,
    >,
    mut fill_lights: Query<
        (&AtmosphereFillLight, &mut DirectionalLight, &mut Transform),
        Without<AtmosphereKeyLight>,
    >,
    mut cameras: Query<(
        &AtmosphereCamera,
        Option<&mut DistanceFog>,
        Option<&mut GeneratedEnvironmentMapLight>,
    )>,
) {
    let Some(atmo) = atmosphere else {
        return;
    };
    let wet = wetness.map(|w| *w);
    let palette = SkyPalette::evaluate(&atmo, wet);

    let elapsed = time.as_ref().map_or(0.0, |t| t.elapsed_secs());
    // The clouds drift on the particles' clock where there is one: a still settles it to
    // the same steps every time and holds it, and the drift starts again from nothing
    // when it does, so the sky of a still does not depend on the frames its loading took.
    let dt = match clock.as_deref() {
        Some(clock) => {
            if clock.settled_this_frame() {
                state.cloud_offset = Vec2::ZERO;
            }
            #[allow(clippy::cast_precision_loss, reason = "a few steps a frame")]
            let steps = clock.steps_this_frame() as f32;
            steps * crate::clock::AshlarClock::STEP_SECONDS
        }
        None => time.as_ref().map_or(0.0, |t| t.delta_secs()),
    };
    if dt > 0.0 {
        let drift = drift.map_or(AshlarCloudDrift::Wind, |drift| *drift);
        state.cloud_offset += drift.velocity(wind.as_deref()) * dt;
    }

    if let Some(mats) = sky_materials.as_deref_mut() {
        let uniform = AshlarSkyUniform::from_atmosphere(
            &atmo,
            &palette,
            state.cloud_offset,
            stars_clock(
                palette.night_t,
                atmo.star_intensity.max(0.0),
                palette.overcast,
                elapsed,
            ),
        );
        for mat_handle in &sky_domes {
            if let Some(mut mat) = mats.get_mut(&mat_handle.0)
                && mat.uniform != uniform
            {
                mat.uniform = uniform;
            }
        }
    }

    let body_pos = palette.body_dir * 24.0;
    for (cfg, mut light, mut tf) in &mut key_lights {
        light.illuminance = cfg.fixed_illuminance.unwrap_or(palette.key_lux);
        light.color = Color::srgb(
            palette.key_srgb[0],
            palette.key_srgb[1],
            palette.key_srgb[2],
        );
        if body_pos.length_squared() > 1e-4 {
            *tf = Transform::from_translation(body_pos).looking_at(Vec3::ZERO, Vec3::Y);
        }
    }

    let fill_dir = Vec3::new(-palette.body_dir.x, 0.42, -palette.body_dir.z).normalize_or_zero();
    for (cfg, mut light, mut tf) in &mut fill_lights {
        light.illuminance = cfg.fixed_illuminance.unwrap_or(palette.fill_lux);
        light.color = Color::srgb(
            palette.fill_srgb[0],
            palette.fill_srgb[1],
            palette.fill_srgb[2],
        );
        if fill_dir.length_squared() > 1e-4 {
            *tf = Transform::from_translation(fill_dir * 16.0).looking_at(Vec3::ZERO, Vec3::Y);
        }
    }

    let cache_key = cubemap_cache_key(&atmo, palette.overcast);
    let cubemap_dirty = state.last_cubemap_key != Some(cache_key);
    let mut new_cubemap: Option<Handle<Image>> = None;
    if cubemap_dirty
        && cameras.iter().any(|(_, _, env)| env.is_some())
        && let Some(imgs) = images.as_deref_mut()
    {
        new_cubemap = Some(imgs.add(cubemap_from_palette(&palette)));
        state.last_cubemap_key = Some(cache_key);
    }

    let target_fog = atmosphere_distance_fog(&atmo, wet);
    for (cam_cfg, fog_opt, env_opt) in &mut cameras {
        if cam_cfg.sync_fog
            && let Some(mut fog) = fog_opt
        {
            *fog = target_fog.clone();
        }
        if let Some(mut env) = env_opt {
            env.intensity = cam_cfg.fixed_ibl_intensity.unwrap_or(palette.ibl_lux);
            if let Some(ref handle) = new_cubemap {
                env.environment_map = handle.clone();
            }
        }
    }
}

/// Plugin registering [`AshlarSkyMaterial`], `sky.wesl`, and real-time synchronization
/// from [`AshlarAtmosphere`] + [`AshlarWetness`] + [`AshlarWind`] to sky domes,
/// directional lights, [`DistanceFog`], and HDR [`GeneratedEnvironmentMapLight`] cubemaps.
#[derive(Default)]
pub struct AtmospherePlugin;

impl Plugin for AtmospherePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<MaterialPlugin<AshlarSkyMaterial>>() {
            app.add_plugins(MaterialPlugin::<AshlarSkyMaterial>::default());
        }
        app.add_plugins(AshlarSoftShadowPlugin)
            .init_resource::<AtmosphereSyncState>()
            .add_systems(Update, sync_atmosphere)
            .add_systems(
                PostUpdate,
                anchor_key_light_cascades
                    .after(SimulationLightSystems::UpdateDirectionalLightCascades)
                    .before(SimulationLightSystems::UpdateLightFrusta),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }

    fn finish(&self, app: &mut App) {
        let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else {
            return;
        };
        shaders
            .insert(
                sky_shader_handle().id(),
                Shader::from_wesl(SKY_WESL, "ashlar/sky.wesl"),
            )
            .unwrap_or_else(|error| panic!("registering ashlar sky shader: {error}"));
    }
}

/// Convert a finite non-negative `f32` radiance sample into IEEE-754 binary16
/// bits, clamping to `[0.0, 65504.0]`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "bounded IEEE-754 binary32 to binary16 bit packing"
)]
fn f32_to_f16_bits(value: f32) -> u16 {
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    let clamped = value.min(65_504.0);
    let bits = clamped.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff).cast_signed() - 127 + 15;
    let mantissa = bits & 0x007f_ffff;
    if exp <= 0 {
        if exp < -10 {
            return sign;
        }
        let shifted = (mantissa | 0x0080_0000) >> (1 - exp + 13);
        return sign | (shifted as u16);
    }
    if exp >= 31 {
        return sign | 0x7bff;
    }
    let rounded = mantissa + 0x0000_1000;
    if (rounded & 0x0080_0000) != 0 {
        let next_exp = exp + 1;
        if next_exp >= 31 {
            return sign | 0x7bff;
        }
        return sign | ((next_exp as u16) << 10);
    }
    sign | ((exp as u16) << 10) | ((rounded >> 13) as u16)
}

/// Outward world-space direction for cubemap `face` (`+X, -X, +Y, -Y, +Z, -Z`)
/// at normalized face coordinates `(u, v)` in `[-1, 1]`.
fn cube_direction(face: u32, u: f32, v: f32) -> Vec3 {
    let raw = match face {
        0 => Vec3::new(1.0, -v, -u),
        1 => Vec3::new(-1.0, -v, u),
        2 => Vec3::new(u, 1.0, v),
        3 => Vec3::new(u, -1.0, -v),
        4 => Vec3::new(u, -v, 1.0),
        _ => Vec3::new(-u, -v, -1.0),
    };
    raw.normalize_or_zero()
}

#[expect(
    clippy::cast_precision_loss,
    reason = "64-texel cubemap coordinates fit exactly in f32"
)]
fn cubemap_from_palette(palette: &SkyPalette) -> Image {
    let texels = (CUBEMAP_SIDE * CUBEMAP_SIDE * 6) as usize;
    let mut data = Vec::with_capacity(texels * 8);
    let inv_side = 1.0 / (CUBEMAP_SIDE as f32);
    for face in 0..6 {
        for row in 0..CUBEMAP_SIDE {
            let v_coord = ((row as f32) + 0.5) * inv_side * 2.0 - 1.0;
            for col in 0..CUBEMAP_SIDE {
                let u_coord = ((col as f32) + 0.5) * inv_side * 2.0 - 1.0;
                let dir = cube_direction(face, u_coord, v_coord);
                let [red, green, blue] = palette.cubemap_radiance(dir);
                for channel in [red, green, blue, 1.0] {
                    data.extend_from_slice(&f32_to_f16_bits(channel).to_le_bytes());
                }
            }
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: CUBEMAP_SIDE,
            height: CUBEMAP_SIDE,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::default(),
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..Default::default()
    });
    image
}

/// Build a six-face HDR (`Rgba16Float`) cubemap [`Image`] directly from an
/// [`AshlarAtmosphere`] configuration (optionally modulated by [`AshlarWetness`]).
#[must_use]
pub fn sky_environment_cubemap_from(
    atmosphere: &AshlarAtmosphere,
    wetness: Option<AshlarWetness>,
) -> Image {
    let palette = SkyPalette::evaluate(atmosphere, wetness);
    cubemap_from_palette(&palette)
}

/// Build a six-face HDR (`Rgba16Float`) cubemap [`Image`] of an outdoor sky,
/// horizon haze and ground bounce for daytime (`night == false`) or moonlight
/// (`night == true`).
#[must_use]
pub fn sky_environment_cubemap(night: bool) -> Image {
    let atmo = if night {
        AshlarAtmosphere::night()
    } else {
        AshlarAtmosphere::day()
    };
    sky_environment_cubemap_from(&atmo, None)
}

/// Upload [`sky_environment_cubemap_from`] into `images` and return a camera-ready
/// [`GeneratedEnvironmentMapLight`].
#[must_use]
pub fn sky_environment_light_from(
    images: &mut Assets<Image>,
    atmosphere: &AshlarAtmosphere,
    wetness: Option<AshlarWetness>,
    intensity_override: Option<f32>,
) -> GeneratedEnvironmentMapLight {
    let palette = SkyPalette::evaluate(atmosphere, wetness);
    GeneratedEnvironmentMapLight {
        environment_map: images.add(cubemap_from_palette(&palette)),
        intensity: intensity_override.unwrap_or(palette.ibl_lux),
        ..Default::default()
    }
}

/// Upload [`sky_environment_cubemap`] into `images` and return a camera-ready
/// [`GeneratedEnvironmentMapLight`] at `intensity` lux.
#[must_use]
pub fn sky_environment_light(
    images: &mut Assets<Image>,
    night: bool,
    intensity: f32,
) -> GeneratedEnvironmentMapLight {
    GeneratedEnvironmentMapLight {
        environment_map: images.add(sky_environment_cubemap(night)),
        intensity,
        ..Default::default()
    }
}

#[cfg(test)]
mod anchor_tests {
    use super::*;

    /// A cascade as Bevy lays it out: 60 m across 2048 texels, snapped to
    /// whole texels from the world's origin, over `ground`.
    fn bevy_cascade(toward_sun: Vec3, ground: Vec3) -> Cascade {
        let world_from_light = Mat4::from_quat(
            Transform::from_translation(toward_sun)
                .looking_at(Vec3::ZERO, Vec3::Y)
                .rotation,
        );
        let texel = 60.0 / 2048.0;
        let c = world_from_light.transpose().transform_point3(ground);
        let centre = Vec3::new(
            (c.x / texel).floor() * texel,
            (c.y / texel).floor() * texel,
            c.z + 40.0,
        );
        let light_from_world = world_from_light.transpose();
        let cascade_from_world = Mat4::from_cols(
            light_from_world.x_axis,
            light_from_world.y_axis,
            light_from_world.z_axis,
            (-centre).extend(1.0),
        );
        let clip_from_cascade = Mat4::from_cols(
            Vec4::new(2.0 / 60.0, 0.0, 0.0, 0.0),
            Vec4::new(0.0, 2.0 / 60.0, 0.0, 0.0),
            Vec4::new(0.0, 0.0, 1.0 / 80.0, 0.0),
            Vec4::new(0.0, 0.0, 1.0, 1.0),
        );
        Cascade {
            world_from_cascade: Mat4::from_cols(
                world_from_light.x_axis,
                world_from_light.y_axis,
                world_from_light.z_axis,
                world_from_light * centre.extend(1.0),
            ),
            clip_from_cascade,
            clip_from_world: clip_from_cascade * cascade_from_world,
            texel_size: texel,
        }
    }

    /// Where in its texel `point` falls, as a fraction of a texel on each axis.
    fn phase(cascade: &Cascade, point: Vec3) -> Vec2 {
        let texels = cascade.clip_from_world.project_point3(point).truncate() * 1024.0;
        texels - texels.floor()
    }

    fn apart(a: Vec2, b: Vec2) -> f32 {
        let d = (a - b).abs();
        d.x.min(1.0 - d.x).max(d.y.min(1.0 - d.y))
    }

    #[test]
    fn an_anchored_grid_stands_still_under_a_creeping_sun_far_from_the_origin() {
        // 300 m out, a point 5 m from the camera, the sun a frame further on
        // (a 24-minute day at 60 Hz turns 7.3e-5 rad a frame).
        let camera = Vec3::new(260.0, 3.0, -150.0);
        let point = camera + Vec3::new(4.0, -2.0, 3.0);
        let sun = |turn: f32| Quat::from_rotation_y(turn) * Vec3::new(0.4, 0.7, -0.6);
        let (before, after) = (
            bevy_cascade(sun(0.0), camera),
            bevy_cascade(sun(7.3e-5), camera),
        );
        let slid = apart(phase(&before, point), phase(&after, point));
        assert!(slid > 0.2, "Bevy's grid slides {slid} of a texel a frame");
        let anchor = shadow_anchor(camera);
        let (before, after) = (
            anchored_cascade(&before, anchor),
            anchored_cascade(&after, anchor),
        );
        let slid = apart(phase(&before, point), phase(&after, point));
        assert!(
            slid < 0.03,
            "the anchored grid slides {slid} of a texel a frame"
        );
    }

    #[test]
    fn anchoring_moves_a_cascade_by_under_a_texel_and_keeps_its_size() {
        let camera = Vec3::new(260.0, 3.0, -150.0);
        let cascade = bevy_cascade(Vec3::new(0.4, 0.7, -0.6), camera);
        let anchored = anchored_cascade(&cascade, shadow_anchor(camera));
        let moved = cascade
            .world_from_cascade
            .w_axis
            .distance(anchored.world_from_cascade.w_axis);
        assert!(moved <= cascade.texel_size, "{moved}");
        assert_eq!(anchored.clip_from_cascade, cascade.clip_from_cascade);
        // The anchor itself sits on a texel corner or centre line of the new grid.
        let at = anchored
            .clip_from_world
            .project_point3(shadow_anchor(camera))
            .truncate()
            * 1024.0;
        let centre = anchored
            .clip_from_world
            .project_point3(anchored.world_from_cascade.w_axis.truncate())
            .truncate()
            * 1024.0;
        let off = at - centre;
        assert!((off - off.round()).abs().max_element() < 1e-2, "{off}");
        // Walking within the anchor's cell keeps the anchor.
        assert_eq!(
            shadow_anchor(camera),
            shadow_anchor(camera + Vec3::new(2.0, 0.5, -1.0))
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settled_clock_puts_the_clouds_where_they_go_whatever_drifted_before() {
        use bevy::ecs::system::RunSystemOnce;
        let offset_after = |drifted: Vec2| {
            let mut world = World::new();
            world.insert_resource(AshlarAtmosphere::day());
            world.insert_resource(AshlarWind {
                direction: Vec2::X,
                strength: 0.6,
                sway_hertz: 0.4,
            });
            world.insert_resource(AtmosphereSyncState {
                last_cubemap_key: None,
                cloud_offset: drifted,
            });
            let mut clock = crate::clock::AshlarClock::default();
            clock.settle(360);
            clock.advance(1.0 / 60.0, true);
            world.insert_resource(clock);
            world
                .run_system_once(sync_atmosphere)
                .expect("the system runs");
            world.resource::<AtmosphereSyncState>().cloud_offset
        };
        let a = offset_after(Vec2::ZERO);
        let b = offset_after(Vec2::new(3.7, -1.2));
        assert!(
            a.x > 0.0,
            "the wind moved them over the settle's steps: {a}"
        );
        assert_eq!(
            a, b,
            "and not by however far they had drifted while loading"
        );
    }

    #[test]
    fn the_clouds_drift_with_the_wind_unless_told_a_speed_of_their_own() {
        let breeze = AshlarWind {
            direction: Vec2::new(3.0, 4.0),
            strength: 0.14,
            sway_hertz: 0.6,
        };
        // With the wind, as the dome always drifted: 0.008 + 0.45 x strength.
        let with_wind = AshlarCloudDrift::Wind.velocity(Some(&breeze));
        assert!((with_wind - Vec2::new(0.6, 0.8) * 0.071).length() < 1e-6);
        assert_eq!(AshlarCloudDrift::Wind.velocity(None), Vec2::ZERO);
        assert_eq!(
            AshlarCloudDrift::Wind.velocity(Some(&AshlarWind::still())),
            Vec2::ZERO
        );
        // A steady deck goes its own way at its own speed, whatever the wind.
        let steady = AshlarCloudDrift::steady(Vec2::new(0.0, -2.0), 12.0);
        let slid = steady.velocity(Some(&breeze));
        assert_eq!(slid, steady.velocity(None));
        assert!(slid.x.abs() < 1e-9 && slid.y < 0.0);
        // Twelve metres a second at a deck two kilometres up is a slide of the
        // pattern's 0.72 units for each deck height, a twentieth of the wind's.
        assert!((slid.length() - 12.0 * 0.72 / CLOUD_DECK_METRES).abs() < 1e-7);
        assert!(slid.length() < with_wind.length() / 15.0);
        assert_eq!(AshlarCloudDrift::STILL.velocity(Some(&breeze)), Vec2::ZERO);
    }

    #[test]
    fn a_lowering_sun_turns_the_sky_toward_it_gold_and_not_mauve() {
        for degrees in [8.0_f32, 12.0, 17.0, 22.0, 28.0] {
            let atmosphere = AshlarAtmosphere::day().with_elevation_deg(degrees);
            let palette = SkyPalette::evaluate(&atmosphere, None);
            let glow = palette.solar_glow;
            // Mauve is red over a green no higher than the blue. Where red
            // leads, green is clear of blue: gold, not mauve.
            assert!(
                glow.x <= glow.y || glow.y > glow.z + 0.08,
                "toward a sun {degrees} degrees up the sky is {glow}"
            );
            if degrees < 18.0 {
                assert!(glow.x > glow.y, "and warm, not {glow}");
            }
            // And the horizon away from it is blue while the sun stands clear.
            if degrees > 12.0 {
                let horizon = palette.horizon;
                assert!(
                    horizon.z > horizon.y && horizon.y > horizon.x,
                    "away from a sun {degrees} degrees up the horizon is {horizon}"
                );
            }
        }
        // A high sun and a set one keep the colours they had.
        assert_eq!(golden_glow(0.0), Vec3::new(0.62, 0.72, 0.88));
        assert_eq!(golden_glow(1.0), Vec3::new(1.24, 0.54, 0.20));
    }

    #[test]
    fn cubemap_has_six_hdr_faces_and_cube_view_dimension() {
        for night in [false, true] {
            let image = sky_environment_cubemap(night);
            assert_eq!(image.texture_descriptor.size.width, CUBEMAP_SIDE);
            assert_eq!(image.texture_descriptor.size.height, CUBEMAP_SIDE);
            assert_eq!(image.texture_descriptor.size.depth_or_array_layers, 6);
            assert_eq!(image.texture_descriptor.format, TextureFormat::Rgba16Float);
            assert_eq!(
                image
                    .texture_view_descriptor
                    .and_then(|desc| desc.dimension),
                Some(TextureViewDimension::Cube)
            );
            let bytes = image.data.as_ref().expect("cubemap bytes");
            assert_eq!(bytes.len(), (CUBEMAP_SIDE * CUBEMAP_SIDE * 6 * 8) as usize);
        }
    }

    /// The dome multiplies its palette by the view's exposure over the one
    /// the palette is written for. That one is a literal in the shader, and
    /// has to be Bevy's default or a default camera would draw another sky.
    #[test]
    fn the_dome_follows_exposure_from_bevys_default() {
        let authored: f32 = SKY_WESL
            .lines()
            .find_map(|line| line.strip_prefix("const SKY_AUTHORED_EXPOSURE: f32 = "))
            .and_then(|rest| rest.trim_end_matches(';').parse().ok())
            .expect("sky.wesl names the exposure its palette is written for");
        let default = bevy::camera::Exposure::default().exposure();
        assert!(
            (authored / default - 1.0).abs() < 1e-3,
            "the palette is written for {authored}, Bevy's default camera exposes at {default}"
        );
        assert!(
            SKY_WESL.contains("view.exposure / SKY_AUTHORED_EXPOSURE"),
            "the dome's radiance does not read the view's exposure"
        );
    }

    #[test]
    fn the_dome_writes_motion_and_no_depth() {
        use bevy::render::render_resource::{DepthStencilState, TextureFormat};
        assert!(<AshlarSkyMaterial as Material>::enable_prepass());
        assert!(!<AshlarSkyMaterial as Material>::enable_shadows());
        let sky = |shader: ShaderRef| matches!(shader, ShaderRef::Handle(handle) if handle == sky_shader_handle());
        assert!(sky(<AshlarSkyMaterial as Material>::prepass_vertex_shader()));
        assert!(sky(
            <AshlarSkyMaterial as Material>::prepass_fragment_shader()
        ));
        // The prepass descriptor as Bevy builds it: depth written, GreaterEqual.
        let mut prepass = RenderPipelineDescriptor {
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: default(),
                bias: default(),
            }),
            ..default()
        };
        specialize_dome(&mut prepass);
        let depth = prepass
            .depth_stencil
            .expect("the prepass keeps its depth state");
        assert_eq!(
            depth.depth_write_enabled,
            Some(false),
            "the dome writes no depth"
        );
        assert_eq!(depth.depth_compare, Some(CompareFunction::GreaterEqual));
        assert_eq!(prepass.primitive.cull_mode, None);
        let fragment = SKY_WESL
            .split("@if(PREPASS_PIPELINE && PREPASS_FRAGMENT) @fragment")
            .nth(1)
            .and_then(|rest| rest.split("@if(!PREPASS_PIPELINE)").next())
            .expect("a prepass fragment");
        assert!(fragment.contains("view.unjittered_clip_from_world * dir"));
        assert!(fragment.contains("previous_view_uniforms.clip_from_world * dir"));
        assert!(fragment.contains("out.motion_vector ="));
    }

    #[test]
    fn day_sun_direction_matches_hero_rig_and_sunset_reddens_horizon() {
        let day = AshlarAtmosphere::day();
        let expected = Vec3::new(-10.0, 18.0, -14.0).normalize();
        assert!(
            day.sun_direction().distance(expected) < 1e-4,
            "day sun {:?} != hero {:?}",
            day.sun_direction(),
            expected
        );

        let day_pal = SkyPalette::evaluate(&day, None);
        let sunset_pal = SkyPalette::evaluate(&AshlarAtmosphere::golden_hour_sunset(), None);
        let night_pal = SkyPalette::evaluate(&AshlarAtmosphere::night(), None);

        assert!(
            day_pal.zenith.z > day_pal.zenith.x * 2.0,
            "midday zenith must be Rayleigh blue: {:?}",
            day_pal.zenith
        );
        assert!(
            sunset_pal.solar_glow.x > sunset_pal.solar_glow.z * 2.0,
            "sunset solar horizon must shift warm golden-amber: {:?}",
            sunset_pal.solar_glow
        );
        assert!(
            night_pal.key_lux < day_pal.key_lux * 0.1,
            "night key lux ({}) must be much dimmer than day ({})",
            night_pal.key_lux,
            day_pal.key_lux
        );

        let storm_overcast = day.effective_overcast(Some(AshlarWetness::rainstorm()));
        assert!(
            storm_overcast > 0.80,
            "rainstorm wetness must thicken effective overcast: {storm_overcast}"
        );
    }

    #[test]
    fn atmosphere_plugin_builds_headless_and_drives_lights_and_sky_uniform() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .insert_resource(AshlarAtmosphere::golden_hour_sunset())
            .add_plugins(AtmospherePlugin);
        app.finish();
        app.cleanup();

        assert!(
            app.world()
                .resource::<Assets<Shader>>()
                .contains(sky_shader_handle().id()),
            "sky.wesl must be registered under its UUID"
        );

        let (dome, key_entity, cam_entity) = {
            let world = app.world_mut();
            let atmo = *world.resource::<AshlarAtmosphere>();
            let sphere = world
                .resource_mut::<Assets<Mesh>>()
                .add(Sphere::new(100.0).mesh().uv(16, 8));
            let mat = world
                .resource_mut::<Assets<AshlarSkyMaterial>>()
                .add(AshlarSkyMaterial::from_atmosphere(&atmo));
            let dome = world
                .spawn((AshlarSkyDome, Mesh3d(sphere), MeshMaterial3d(mat.clone())))
                .id();
            let key_entity = world
                .spawn((
                    AtmosphereKeyLight::default(),
                    DirectionalLight::default(),
                    Transform::default(),
                ))
                .id();
            let cam_entity = world
                .spawn((
                    AtmosphereCamera::default(),
                    DistanceFog::default(),
                    Transform::default(),
                ))
                .id();
            (dome, key_entity, cam_entity)
        };

        app.update();

        let light = app
            .world()
            .get::<DirectionalLight>(key_entity)
            .expect("key directional light");
        assert!(light.illuminance > 3_000.0 && light.illuminance < 11_000.0);

        // Switch live to night and verify light + sky uniform follow.
        *app.world_mut().resource_mut::<AshlarAtmosphere>() = AshlarAtmosphere::night();
        app.update();

        let night_light = app
            .world()
            .get::<DirectionalLight>(key_entity)
            .expect("night directional light");
        assert!((night_light.illuminance - 600.0).abs() < 1.0);
        let mat_handle = app
            .world()
            .get::<MeshMaterial3d<AshlarSkyMaterial>>(dome)
            .expect("sky dome material handle");
        let sky_mat = app
            .world()
            .resource::<Assets<AshlarSkyMaterial>>()
            .get(&mat_handle.0)
            .expect("sky dome material asset");
        assert!(sky_mat.uniform.solar_glow.w > 0.95);
        assert!(app.world().get::<DistanceFog>(cam_entity).is_some());
    }

    #[test]
    fn a_still_day_sky_is_not_rewritten_from_frame_to_frame_and_a_night_sky_twinkles() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .insert_resource(AshlarAtmosphere::day())
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_millis(16),
            ))
            .add_plugins(AtmospherePlugin);
        app.finish();
        app.cleanup();
        let material = {
            let world = app.world_mut();
            let atmo = *world.resource::<AshlarAtmosphere>();
            let material = world
                .resource_mut::<Assets<AshlarSkyMaterial>>()
                .add(AshlarSkyMaterial::from_atmosphere(&atmo));
            world.spawn((AshlarSkyDome, MeshMaterial3d(material.clone())));
            material
        };
        let rewrites = |app: &mut App| {
            app.update();
            let mut events = app
                .world_mut()
                .resource_mut::<Messages<AssetEvent<AshlarSkyMaterial>>>();
            let modified = events
                .drain()
                .filter(|event| event.is_modified(material.id()))
                .count();
            let clock = app
                .world()
                .resource::<Assets<AshlarSkyMaterial>>()
                .get(&material)
                .expect("the dome's material")
                .uniform
                .clouds
                .z;
            (modified, clock)
        };
        rewrites(&mut app);
        rewrites(&mut app);
        for _ in 0..3 {
            assert_eq!(rewrites(&mut app), (0, 0.0), "no star shows by day");
        }

        *app.world_mut().resource_mut::<AshlarAtmosphere>() = AshlarAtmosphere::night();
        let (_, before) = rewrites(&mut app);
        let (modified, after) = rewrites(&mut app);
        assert!(
            after > before && before > 0.0,
            "the stars twinkle by the clock"
        );
        assert_eq!(modified, 1, "so the night sky changes every frame");
    }

    #[test]
    fn key_and_environment_illuminance_are_what_the_sun_and_sky_get() {
        let noon = AshlarAtmosphere::day().with_elevation_deg(60.0);
        let dusk = AshlarAtmosphere::day().with_elevation_deg(-1.0);
        let overcast = AshlarAtmosphere {
            cloud_coverage: 1.0,
            ..AshlarAtmosphere::overcast_storm()
        };
        let mut seen = Vec::new();
        for (what, atmosphere) in [("noon", noon), ("dusk", dusk), ("overcast", overcast)] {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, AssetPlugin::default()))
                .init_asset::<Shader>()
                .init_asset::<Image>()
                .init_asset::<Mesh>()
                .init_asset::<StandardMaterial>()
                .insert_resource(atmosphere)
                .add_plugins(AtmospherePlugin);
            app.finish();
            app.cleanup();
            let key = app
                .world_mut()
                .spawn((
                    AtmosphereKeyLight::default(),
                    DirectionalLight::default(),
                    Transform::default(),
                ))
                .id();
            let camera = app
                .world_mut()
                .spawn((
                    AtmosphereCamera::default(),
                    GeneratedEnvironmentMapLight::default(),
                    Transform::default(),
                ))
                .id();
            app.update();
            let lux = app
                .world()
                .get::<DirectionalLight>(key)
                .expect("the key")
                .illuminance;
            let ibl = app
                .world()
                .get::<GeneratedEnvironmentMapLight>(camera)
                .expect("the camera's environment")
                .intensity;
            assert!(
                (lux - atmosphere.key_illuminance(None)).abs() < 1e-3,
                "{what}: the key gets {lux}, the accessor says {}",
                atmosphere.key_illuminance(None)
            );
            assert!(
                (ibl - atmosphere.environment_illuminance(None)).abs() < 1e-3,
                "{what}: the sky gets {ibl}, the accessor says {}",
                atmosphere.environment_illuminance(None)
            );
            seen.push((lux, ibl));
        }
        // Three different skies, so the accessors are not one number.
        assert!(
            seen[0].0 > seen[2].0 && (seen[2].0 - seen[1].0).abs() > 1.0,
            "{seen:?}"
        );
        assert!(seen[0].1 > seen[1].1, "{seen:?}");
        // The storm's wetness thickens the cloud, and both follow it.
        let wet = Some(AshlarWetness::rainstorm());
        assert!(noon.key_illuminance(wet) < noon.key_illuminance(None));
        assert!(noon.environment_illuminance(wet) < noon.environment_illuminance(None));
    }

    #[test]
    fn the_star_clock_stops_where_the_shader_draws_no_star() {
        let ticks = |night_t, stars, overcast| stars_clock(night_t, stars, overcast, 7.0) > 0.0;
        assert!(!ticks(0.005, 1.0, 0.0), "dusk, below the shader's 0.01");
        assert!(!ticks(0.5, 0.0005, 0.0), "stars too faint to draw");
        assert!(!ticks(0.5, 1.0, 1.0), "a full overcast");
        assert!(ticks(0.02, 1.0, 0.9), "a few stars through cloud");
    }
}
