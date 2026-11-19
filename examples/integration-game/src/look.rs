//! The look: what the camera and the room lights do to the picture.
//!
//! A [`Look`] is the tonemapper, the colour grade, the bloom by day and by
//! night, the film's grain and vignette, how thick the haze is, how much the
//! sky lights the world, the light that has bounced round a room, and the
//! room lights' own [`LampLook`]. The slice carries three, in the order `F4`
//! steps through them:
//!
//! - `plain`: the slice's old camera and lamp colours, with the faults fixed.
//! - `soft`, the default: warm lamps in pools, rooms that fall off into
//!   brown corners, a halo round what is bright, haze down the street and a
//!   trace of grain.
//! - `heavy`: `soft` pushed further, darker and hazier, on `AgX`.
//!
//! Every look draws the same world. What a surface looks like is content and
//! lives in `integration-content`; a look only changes how the camera sees it
//! and how the lamps shine. WebGL2 has no HDR target, so its looks have no
//! bloom, and the rest is the same.
//!
//! The material uniforms are rewritten whenever [`AshlarInteriorLight`]
//! changes, so the indoor light is written in 32nds of the night and of the
//! storm and at most four times a second, as the weather is.
use ashlar_bevy::prelude::{
    AshlarAtmosphere, AshlarFilm, AshlarInteriorLight, AshlarWetness, AtmosphereCamera,
    AtmosphereKeyLight,
};
use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    post_process::bloom::Bloom,
    prelude::*,
    render::view::{ColorGrading, ColorGradingGlobal, ColorGradingSection},
};

use crate::{
    Profile, SliceCamera,
    lights::{LampLook, Lamps, night},
    sky::{self, DayCycle, Weather},
};

/// A blackbody's colour at 4000 K, linear RGB with its brightest channel 1.
pub const K4000: [f32; 3] = [1.0, 0.632, 0.370];
/// At 2700 K.
pub const K2700: [f32; 3] = [1.0, 0.397, 0.095];

/// How far the exposure opens indoors by night in `soft` and in `heavy`,
/// stops: more than their lamps' own [`LampLook::open_ev`] says.
pub const NIGHT_OPEN_EV: [f32; 2] = [1.6, 1.3];

/// One named look: everything the camera and the room lights do to the
/// picture.
#[derive(Clone)]
pub struct Look {
    /// `"plain"`, `"soft"` or `"heavy"`.
    pub name: &'static str,
    /// The camera's tonemapper.
    pub tonemapping: Tonemapping,
    /// The camera's colour grade.
    pub grade: ColorGrading,
    /// Bloom by day and by night; `None` for none, always under WebGL2.
    pub bloom: [Option<Bloom>; 2],
    /// Grain and vignette.
    pub film: AshlarFilm,
    /// What the mist's density is multiplied by, by day, by night and in a
    /// full storm.
    pub haze: [f32; 3],
    /// What the sky's environment light is multiplied by. The slice has no
    /// fill light, so this is all the sky gives a face the sun misses.
    pub ibl_gain: f32,
    /// The outdoor `GlobalAmbientLight` at full day, cd/m², and its colour.
    pub ambient: (f32, [f32; 3]),
    /// The indoor bounce by day and by night, cd/m², and its colour.
    pub bounce: [(f32, [f32; 3]); 2],
    /// `AshlarInteriorLight::mapped_room_light` by day and by night.
    pub mapped_room_light: [f32; 2],
    /// How the room lights shine, and how far the exposure opens indoors.
    pub lamps: LampLook,
}

impl std::fmt::Debug for Look {
    // `ColorGrading` and `Bloom` do not all print, so the look prints what
    // tells one from another.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Look")
            .field("name", &self.name)
            .field("tonemapping", &self.tonemapping)
            .field(
                "bloom",
                &self
                    .bloom
                    .each_ref()
                    .map(|b| b.as_ref().map(|b| b.intensity)),
            )
            .field("film", &self.film)
            .field("haze", &self.haze)
            .field("ibl_gain", &self.ibl_gain)
            .field("ambient", &self.ambient)
            .field("bounce", &self.bounce)
            .finish_non_exhaustive()
    }
}

/// Bloom at `intensity`, otherwise Bevy's `NATURAL`.
fn bloom(intensity: f32) -> Bloom {
    Bloom {
        intensity,
        ..Bloom::NATURAL
    }
}

/// A colour grade from its global values and its three sections' `lift`,
/// `contrast`, `gain` and saturations.
#[allow(
    clippy::too_many_arguments,
    reason = "the grade's numbers, in one place"
)]
fn grade(
    temperature: f32,
    tint: f32,
    post_saturation: f32,
    exposure: f32,
    lift: f32,
    contrast: f32,
    gain: f32,
    saturation: [f32; 3],
) -> ColorGrading {
    let section = ColorGradingSection::default();
    ColorGrading {
        global: ColorGradingGlobal {
            exposure,
            temperature,
            tint,
            post_saturation,
            ..ColorGradingGlobal::default()
        },
        shadows: ColorGradingSection {
            lift,
            saturation: saturation[0],
            ..section
        },
        midtones: ColorGradingSection {
            contrast,
            saturation: saturation[1],
            ..section
        },
        highlights: ColorGradingSection {
            gain,
            saturation: saturation[2],
            ..section
        },
    }
}

impl Look {
    /// The slice's old tone and lamps, with every fault fixed: `AcesFitted`,
    /// no grade, no film, bloom only by night, the haze as the sky makes it.
    #[must_use]
    pub fn plain(profile: Profile) -> Self {
        let desktop = profile == Profile::Desktop;
        Self {
            name: "plain",
            tonemapping: Tonemapping::AcesFitted,
            grade: ColorGrading::default(),
            bloom: [None, desktop.then_some(Bloom::NATURAL)],
            film: AshlarFilm::OFF,
            haze: [1.0, 1.0, 1.0],
            ibl_gain: 1.45,
            ambient: (if desktop { 70.0 } else { 560.0 }, [1.0; 3]),
            bounce: [(0.0, [1.0; 3]), (0.0, [1.0; 3])],
            mapped_room_light: [0.2, 1.0],
            lamps: LampLook::PLAIN,
        }
    }

    /// The default: `TonyMcMapface`, a slight warm grade with the black lifted
    /// out of the deepest shadow, a soft halo by day, grain, a vignette, and
    /// haze that takes the far end of the village.
    #[must_use]
    pub fn soft(profile: Profile) -> Self {
        let desktop = profile == Profile::Desktop;
        Self {
            name: "soft",
            tonemapping: Tonemapping::TonyMcMapface,
            // Bevy's temperature moves only the white point's x, which takes a
            // blue sky to lilac; the tint moves y with it, along the line from
            // daylight to lamplight, so the warming reads as amber.
            grade: grade(
                0.018,
                -0.013,
                0.92,
                0.0,
                0.002,
                0.95,
                0.97,
                [0.92, 0.92, 0.94],
            ),
            bloom: if desktop {
                [Some(bloom(0.08)), Some(bloom(0.16))]
            } else {
                [None, None]
            },
            film: AshlarFilm::new(0.022, 1.5, 0.18, 0.55),
            haze: [2.2, 1.5, 1.6],
            ibl_gain: 1.35,
            ambient: (if desktop { 60.0 } else { 520.0 }, [1.0, 0.96, 0.90]),
            bounce: [(32.0, K4000), (40.0, K2700)],
            mapped_room_light: [0.2, 1.0],
            // A room by night is its lamp and the bounce alone, and at 1 EV
            // open it read black past the lamp's pool; 1.6 lets the walls and
            // the ceiling be made out.
            lamps: LampLook {
                open_ev: [LampLook::SOFT.open_ev[0], NIGHT_OPEN_EV[0]],
                ..LampLook::SOFT
            },
        }
    }

    /// `soft` pushed further: `AgX`'s faded print, darker rooms, thicker haze,
    /// more grain and a stronger vignette.
    #[must_use]
    pub fn heavy(profile: Profile) -> Self {
        let desktop = profile == Profile::Desktop;
        Self {
            name: "heavy",
            tonemapping: Tonemapping::AgX,
            grade: grade(
                0.03,
                -0.022,
                0.84,
                -0.15,
                0.005,
                0.90,
                0.94,
                [0.85, 0.86, 0.86],
            ),
            bloom: if desktop {
                [Some(bloom(0.14)), Some(bloom(0.24))]
            } else {
                [None, None]
            },
            film: AshlarFilm::new(0.040, 2.0, 0.30, 0.45),
            haze: [3.2, 2.0, 2.0],
            ibl_gain: 1.20,
            ambient: (if desktop { 50.0 } else { 470.0 }, [1.0, 0.93, 0.84]),
            bounce: [(24.0, K4000), (26.0, K2700)],
            mapped_room_light: [0.15, 1.0],
            lamps: LampLook {
                open_ev: [LampLook::HEAVY.open_ev[0], NIGHT_OPEN_EV[1]],
                ..LampLook::HEAVY
            },
        }
    }

    /// The bloom for a night factor of `night`: the night's from half way.
    #[must_use]
    pub fn bloom_at(&self, night: f32) -> Option<&Bloom> {
        self.bloom[usize::from(night >= 0.5)].as_ref()
    }

    /// The outdoor ambient's brightness with the sun at `sun_elevation`:
    /// a tenth of it at night and all of it once the sun is 17° up.
    #[must_use]
    pub fn ambient_at(&self, sun_elevation: f32) -> f32 {
        let daylight = ((sun_elevation + 0.1) / 0.4).clamp(0.0, 1.0);
        self.ambient.0 * (0.1 + 0.9 * daylight * daylight)
    }

    /// The indoor light at a night factor of `night` and `storm` of the way
    /// into a storm. The bounce blends from the day's to the night's, and a
    /// storm takes up to half the day's; far windows glow only by night.
    #[must_use]
    pub fn interior_at(&self, night: f32, storm: f32) -> AshlarInteriorLight {
        let n = night.clamp(0.0, 1.0);
        let [(day, day_colour), (dark, dark_colour)] = self.bounce;
        let day = day * (1.0 - 0.5 * storm.clamp(0.0, 1.0));
        AshlarInteriorLight {
            bounce: std::array::from_fn(|k| mix(day * day_colour[k], dark * dark_colour[k], n)),
            window_glow: n,
            mapped_room_light: mix(self.mapped_room_light[0], self.mapped_room_light[1], n),
        }
    }
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What a storm `level` of the way in leaves of the sun: all of it until
/// 0.15, an eighth of it from 0.85. With the clouds' own cut that is about a
/// twentieth of a clear sun in the full storm.
#[must_use]
pub fn storm_key(level: f32) -> f32 {
    mix(1.0, 0.12, smoothstep(0.15, 0.85, level))
}

/// The storm level from which the sun casts no shadow: the key is about a
/// twentieth of a clear sun there, and the shadows going cannot be seen.
pub const STORM_SHADOWLESS: f32 = 0.8;

/// What the mist is multiplied by, from a look's `haze` gains, at a night
/// factor of `night` and `storm` of the way into a storm.
#[must_use]
pub fn haze_gain(haze: [f32; 3], night: f32, storm: f32) -> f32 {
    mix(
        mix(haze[0], haze[1], night.clamp(0.0, 1.0)),
        haze[2],
        storm.clamp(0.0, 1.0),
    )
}

/// The looks `F4` steps through, and which is on.
#[derive(Resource, Clone, Debug)]
pub struct Looks {
    /// Every look, in the order `F4` steps.
    pub all: Vec<Look>,
    /// The index of the one on.
    pub current: usize,
}

impl Looks {
    /// `plain`, `soft` and `heavy` for `profile`, with `soft` on.
    #[must_use]
    pub fn for_profile(profile: Profile) -> Self {
        Self {
            all: vec![
                Look::plain(profile),
                Look::soft(profile),
                Look::heavy(profile),
            ],
            current: 1,
        }
    }

    /// The next look, wrapping.
    pub fn step(&mut self) {
        self.current = (self.current + 1) % self.all.len().max(1);
    }

    /// Turn on the look called `name`; false if there is none.
    pub fn select(&mut self, name: &str) -> bool {
        let Some(index) = self.all.iter().position(|look| look.name == name) else {
            return false;
        };
        self.current = index;
        true
    }

    /// The look on.
    ///
    /// # Panics
    ///
    /// The list is empty.
    #[must_use]
    pub fn look(&self) -> &Look {
        &self.all[self.current]
    }

    /// The names of every look, in order.
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        self.all.iter().map(|look| look.name).collect()
    }
}

/// What a camera was last dressed in: the look and whether it was night.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dressed {
    /// The index of the look.
    pub look: usize,
    /// Whether the night's bloom is on.
    pub night: bool,
}

/// Registers the looks for the app's [`Profile`], `F4`, and the systems that
/// write the look to the camera, the sky and the rooms.
pub fn plugin(app: &mut App) {
    let profile = app
        .world()
        .get_resource::<Profile>()
        .copied()
        .unwrap_or(Profile::Desktop);
    let looks = Looks::for_profile(profile);
    app.insert_resource(Lamps(looks.look().lamps))
        .insert_resource(looks)
        .init_resource::<AshlarInteriorLight>()
        .add_systems(
            Update,
            (keys, (dress_camera, light_sky, light_rooms))
                .chain()
                .after(sky::write_atmosphere),
        );
}

fn keys(keys: Option<Res<ButtonInput<KeyCode>>>, mut looks: ResMut<Looks>) {
    if keys.is_some_and(|keys| keys.just_pressed(KeyCode::F4)) {
        looks.step();
        info!("look: {}", looks.look().name);
    }
}

/// The hour and the storm level, noon and dry without a clock or weather.
fn hour_and_storm(day: Option<&DayCycle>, weather: Option<&Weather>) -> (f32, f32) {
    (
        day.map_or(12.0, |d| d.hour),
        weather.map_or(0.0, |w| w.level),
    )
}

/// Put the look's tonemapper, grade, film and bloom on the camera when the
/// look changes or night falls.
fn dress_camera(
    mut commands: Commands,
    looks: Res<Looks>,
    day: Option<Res<DayCycle>>,
    cameras: Query<(Entity, Option<&Dressed>), With<SliceCamera>>,
) {
    let (hour, _) = hour_and_storm(day.as_deref(), None);
    let n = night(hour);
    let wanted = Dressed {
        look: looks.current,
        night: n >= 0.5,
    };
    let look = looks.look();
    for (camera, dressed) in &cameras {
        if dressed == Some(&wanted) {
            continue;
        }
        let mut camera = commands.entity(camera);
        camera.insert((look.tonemapping, look.grade.clone(), look.film, wanted));
        match look.bloom_at(n) {
            Some(bloom) => camera.insert(bloom.clone()),
            None => camera.remove::<Bloom>(),
        };
    }
}

/// The sun through the storm and its shadow, the sky's light times the look's
/// gain, and the outdoor ambient.
#[allow(clippy::type_complexity, reason = "a Bevy query")]
fn light_sky(
    looks: Res<Looks>,
    weather: Option<Res<Weather>>,
    atmosphere: Option<Res<AshlarAtmosphere>>,
    wetness: Option<Res<AshlarWetness>>,
    mut keys: Query<(&mut AtmosphereKeyLight, &mut DirectionalLight)>,
    mut cameras: Query<&mut AtmosphereCamera, With<SliceCamera>>,
    ambient: Option<ResMut<GlobalAmbientLight>>,
) {
    let Some(atmosphere) = atmosphere else {
        return;
    };
    let look = looks.look();
    let wet = wetness.map(|w| *w);
    let (_, level) = hour_and_storm(None, weather.as_deref());
    let key = atmosphere.key_illuminance(wet) * storm_key(level);
    let shadows = level < STORM_SHADOWLESS;
    for (mut config, mut light) in &mut keys {
        if config
            .fixed_illuminance
            .is_none_or(|lux| (lux - key).abs() > 0.5)
        {
            config.fixed_illuminance = Some(key);
        }
        if light.shadow_maps_enabled != shadows {
            light.shadow_maps_enabled = shadows;
        }
    }
    let ibl = atmosphere.environment_illuminance(wet) * look.ibl_gain;
    for mut camera in &mut cameras {
        if camera
            .fixed_ibl_intensity
            .is_none_or(|lux| (lux - ibl).abs() > 0.5)
        {
            camera.fixed_ibl_intensity = Some(ibl);
        }
    }
    if let Some(mut light) = ambient {
        let brightness = look.ambient_at(atmosphere.sun_elevation);
        let [r, g, b] = look.ambient.1;
        let colour = Color::linear_rgb(r, g, b);
        if (light.brightness - brightness).abs() > 0.05 || light.color != colour {
            light.brightness = brightness;
            light.color = colour;
        }
    }
}

/// The 32nds the indoor light is written in.
pub const ROOM_STEPS: f32 = 32.0;

/// When the indoor light was last written, and for what.
#[derive(Default)]
struct RoomWrite {
    /// The look and the night and storm in 32nds.
    key: Option<(usize, u8, u8)>,
    /// Seconds since.
    since: f32,
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a factor in 0..=1 times 32"
)]
fn steps(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * ROOM_STEPS).round() as u8
}

/// The indoor bounce and the far windows' glow, in 32nds of the night and
/// the storm and at most four times a second, and the look's lamps.
fn light_rooms(
    time: Res<Time>,
    looks: Res<Looks>,
    day: Option<Res<DayCycle>>,
    weather: Option<Res<Weather>>,
    mut interior: ResMut<AshlarInteriorLight>,
    mut lamps: ResMut<Lamps>,
    mut written: Local<RoomWrite>,
) {
    let look = looks.look();
    lamps.set_if_neq(Lamps(look.lamps));
    let (hour, level) = hour_and_storm(day.as_deref(), weather.as_deref());
    written.since += time.delta_secs();
    let key = (looks.current, steps(night(hour)), steps(level));
    let new_look = written.key.is_none_or(|(old, ..)| old != looks.current);
    if written.key == Some(key) || (!new_look && written.since < sky::SHORTEST_WRITE) {
        return;
    }
    written.key = Some(key);
    written.since = 0.0;
    interior
        .set_if_neq(look.interior_at(f32::from(key.1) / ROOM_STEPS, f32::from(key.2) / ROOM_STEPS));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_storm_leaves_an_eighth_of_the_sun_and_a_dry_day_all_of_it() {
        assert!((storm_key(0.0) - 1.0).abs() < 1e-6);
        assert!((storm_key(0.15) - 1.0).abs() < 1e-6);
        assert!((storm_key(1.0) - 0.12).abs() < 1e-6);
        assert!(storm_key(0.5) < 0.7 && storm_key(0.5) > 0.4);
    }

    #[test]
    fn the_bounce_is_off_in_plain_and_warmer_by_night_in_soft() {
        let plain = Look::plain(Profile::Desktop).interior_at(0.0, 0.0);
        assert_eq!(plain.bounce, [0.0; 3]);
        let soft = Look::soft(Profile::Desktop);
        let day = soft.interior_at(0.0, 0.0);
        let storm = soft.interior_at(0.0, 1.0);
        let full = soft.bounce[0].0;
        assert!(full > 0.0);
        assert!((day.bounce[0] - full).abs() < 1e-4);
        assert!((storm.bounce[0] - 0.5 * full).abs() < 1e-4, "{storm:?}");
        let dark = soft.interior_at(1.0, 0.0);
        assert!(dark.bounce[2] / dark.bounce[0] < day.bounce[2] / day.bounce[0]);
    }
}
