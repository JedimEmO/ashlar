//! The day and the weather.
//!
//! The sky runs a day in eight minutes. [`DayCycle`] keeps the clock and
//! rewrites `AshlarAtmosphere` every frame from it, and the atmosphere plugin
//! moves the sun, the moon, the fog and the sky dome to match. Dawn is at
//! 06:00 and noon puts the sun 54° up; the moon is the sun's mirror, so the
//! night is lit from where the day was.
//!
//! [`Weather`] brings a rainstorm in over twenty seconds and takes it away
//! again. The storm is the sky clouding over, the fog thickening, the wind
//! rising and every surface wetting. Clouds and fog follow the storm's level
//! continuously, since they are one material and one camera. Wetness and wind
//! are another matter: a change to either rewrites every surface material in
//! view, so they are written in sixteenths of the storm and at most four
//! times a second. A whole storm coming in rewrites the materials sixteen
//! times, not twelve hundred.
//!
//! Keys: `T` pauses and resumes the day, `[` and `]` move it an hour, `N`
//! jumps between noon and 23:00, `R` brings the storm in or out.
use std::f32::consts::{PI, TAU};

use ashlar_bevy::prelude::{AshlarAtmosphere, AshlarWetness, AshlarWind};
use bevy::{post_process::bloom::Bloom, prelude::*};

use crate::{Profile, SliceCamera};

/// The clock the sky runs on.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct DayCycle {
    /// Hours since midnight, `0..24`.
    pub hour: f32,
    /// Real minutes a whole day takes.
    pub minutes_per_day: f32,
    /// Whether the clock moves.
    pub running: bool,
    /// The day it is, from 1.
    pub day: u32,
}

impl Default for DayCycle {
    fn default() -> Self {
        Self {
            hour: 10.0,
            minutes_per_day: 8.0,
            running: true,
            day: 1,
        }
    }
}

impl DayCycle {
    /// Move the clock on by `seconds` of real time, if it is running, and
    /// count a day each time it passes midnight.
    pub fn advance(&mut self, seconds: f32) {
        if self.running && self.minutes_per_day > 0.0 {
            let hours = f64::from(seconds) * 24.0 / (60.0 * f64::from(self.minutes_per_day));
            self.turn(hours);
        }
    }

    /// Move the clock by `hours`, wrapping round midnight: a day more each
    /// time it passes midnight going forward, a day less going back, and
    /// never before day 1.
    pub fn shift(&mut self, hours: f32) {
        self.turn(f64::from(hours));
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "an hour of the day is a few digits, and a day count a few more"
    )]
    fn turn(&mut self, hours: f64) {
        let hour = f64::from(self.hour) + hours;
        let days = (hour / 24.0).floor() as i64;
        self.hour = hour.rem_euclid(24.0) as f32;
        // `rem_euclid` can round up to 24 itself for a hair under midnight.
        if self.hour >= 24.0 {
            self.hour = 0.0;
        }
        let day = (i64::from(self.day) + days).clamp(1, i64::from(u32::MAX));
        self.day = u32::try_from(day).unwrap_or(1);
    }
}

/// The sun's elevation at `hour`, radians: zero at 06:00 and 18:00, 0.95 at
/// noon and −0.95 at midnight.
#[must_use]
pub fn sun_elevation(hour: f32) -> f32 {
    0.95 * (TAU * (hour - 6.0) / 24.0).sin()
}

/// The sun's azimuth at `hour`, radians in the atmosphere's convention
/// (`0` along `+X`): east at dawn, south (`-Z`) at noon, west at dusk.
#[must_use]
pub fn sun_azimuth(hour: f32) -> f32 {
    -PI * (hour - 6.0) / 12.0
}

/// The storm: whether it is coming or going, and how far it has got.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    /// Whether the storm is coming in.
    pub storm: bool,
    /// How far in it is, `0` dry and `1` the full storm.
    pub level: f32,
    /// The sixteenth last written to the surfaces, `None` before the first.
    written: Option<u8>,
    /// Seconds since the last write.
    since: f32,
}

impl Default for Weather {
    fn default() -> Self {
        Self::settled(false)
    }
}

impl Weather {
    /// The weather already arrived: the full storm, or dry.
    #[must_use]
    pub fn settled(storm: bool) -> Self {
        Self {
            storm,
            level: if storm { 1.0 } else { 0.0 },
            written: None,
            since: f32::INFINITY,
        }
    }
}

/// How fast the storm comes in or goes, of a whole storm a second.
pub const STORM_RATE: f32 = 1.0 / 20.0;

/// The steps wetness and wind are written in.
pub const STORM_STEPS: u8 = 16;

/// The shortest time between two writes, seconds.
pub const SHORTEST_WRITE: f32 = 0.25;

/// The storm's level in sixteenths, rounded.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a level in 0..=1 times sixteen"
)]
fn sixteenths(level: f32) -> u8 {
    (level.clamp(0.0, 1.0) * f32::from(STORM_STEPS)).round() as u8
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    from * (1.0 - t) + to * t
}

/// The surfaces' wetness `t` of the way into the storm.
#[must_use]
pub fn wetness_at(t: f32) -> AshlarWetness {
    let (dry, wet) = (AshlarWetness::dry(), AshlarWetness::rainstorm());
    AshlarWetness {
        wetness: mix(dry.wetness, wet.wetness, t),
        rain_intensity: mix(dry.rain_intensity, wet.rain_intensity, t),
        puddle_coverage: mix(dry.puddle_coverage, wet.puddle_coverage, t),
        ripple_speed: mix(dry.ripple_speed, wet.ripple_speed, t),
    }
}

/// The wind `t` of the way into the storm: the library's breeze rising to a
/// gale that sways banners and canopies harder.
#[must_use]
pub fn wind_at(t: f32) -> AshlarWind {
    AshlarWind {
        strength: mix(0.168, 0.25, t),
        sway_hertz: mix(0.85, 1.1, t),
        ..AshlarWind::default()
    }
}

/// Registers the clock, the weather and the systems that drive the sky.
pub fn plugin(app: &mut App) {
    app.init_resource::<DayCycle>()
        .init_resource::<Weather>()
        .init_resource::<AshlarAtmosphere>()
        .insert_resource(AshlarWetness::dry())
        .insert_resource(AshlarWind::default())
        .add_systems(
            Update,
            (
                (keys, advance_day, advance_weather, write_atmosphere).chain(),
                night_bloom,
            ),
        );
}

fn keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut day: ResMut<DayCycle>,
    mut weather: ResMut<Weather>,
) {
    let Some(keys) = keys else {
        return;
    };
    if keys.just_pressed(KeyCode::KeyT) {
        day.running = !day.running;
    }
    if keys.just_pressed(KeyCode::BracketLeft) {
        day.shift(-1.0);
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        day.shift(1.0);
    }
    if keys.just_pressed(KeyCode::KeyN) {
        day.hour = if (6.0..18.0).contains(&day.hour) {
            23.0
        } else {
            12.0
        };
    }
    if keys.just_pressed(KeyCode::KeyR) {
        weather.storm = !weather.storm;
    }
}

fn advance_day(time: Res<Time>, mut day: ResMut<DayCycle>) {
    if day.running {
        day.advance(time.delta_secs());
    }
}

/// Move the storm on, and write wetness and wind when its sixteenth changes
/// and the last write is a quarter of a second old.
fn advance_weather(
    time: Res<Time>,
    mut weather: ResMut<Weather>,
    mut wetness: ResMut<AshlarWetness>,
    mut wind: ResMut<AshlarWind>,
) {
    let seconds = time.delta_secs();
    let target = if weather.storm { 1.0 } else { 0.0 };
    let step = STORM_RATE * seconds;
    let level = weather.level;
    let next = if (target - level).abs() <= step {
        target
    } else {
        level + step.copysign(target - level)
    };
    // Bypassing change detection here: the weather moves every frame and
    // nothing reads its change.
    let weather = weather.bypass_change_detection();
    weather.level = next;
    weather.since += seconds;
    let wanted = sixteenths(next);
    if weather.written == Some(wanted) || weather.since < SHORTEST_WRITE {
        return;
    }
    weather.written = Some(wanted);
    weather.since = 0.0;
    let t = f32::from(wanted) / f32::from(STORM_STEPS);
    wetness.set_if_neq(wetness_at(t));
    wind.set_if_neq(wind_at(t));
}

/// The atmosphere for this hour and this much storm.
#[must_use]
pub fn atmosphere_at(hour: f32, storm: f32) -> AshlarAtmosphere {
    let (clear, overcast) = (AshlarAtmosphere::day(), AshlarAtmosphere::overcast_storm());
    let t = storm.clamp(0.0, 1.0);
    AshlarAtmosphere {
        sun_azimuth: sun_azimuth(hour),
        sun_elevation: sun_elevation(hour),
        cloud_coverage: mix(clear.cloud_coverage, overcast.cloud_coverage, t),
        haze: mix(clear.haze, overcast.haze, t),
        mist_density: mix(clear.mist_density, overcast.mist_density, t),
        star_intensity: 1.0,
    }
}

/// The ambient light by day on each profile. WebGL2 has no environment map,
/// so the ambient carries the sky's share.
fn ambient(profile: Profile) -> f32 {
    match profile {
        Profile::Desktop => 70.0,
        Profile::WebGl2 => 560.0,
    }
}

fn write_atmosphere(
    day: Res<DayCycle>,
    weather: Res<Weather>,
    profile: Option<Res<Profile>>,
    mut atmosphere: ResMut<AshlarAtmosphere>,
    ambient_light: Option<ResMut<GlobalAmbientLight>>,
) {
    let wanted = atmosphere_at(day.hour, weather.level);
    atmosphere.set_if_neq(wanted);
    if let (Some(mut light), Some(profile)) = (ambient_light, profile) {
        // From a tenth at night to all of it once the sun is 17° up.
        let daylight = ((wanted.sun_elevation + 0.1) / 0.4).clamp(0.0, 1.0);
        let brightness = ambient(*profile) * (0.1 + 0.9 * daylight * daylight);
        if (light.brightness - brightness).abs() > 0.05 {
            light.brightness = brightness;
        }
    }
}

/// Bloom by night on a desktop, which is what turns a lamp into a glow.
/// WebGL2 has no HDR target to bloom from.
fn night_bloom(
    mut commands: Commands,
    profile: Option<Res<Profile>>,
    atmosphere: Res<AshlarAtmosphere>,
    cameras: Query<(Entity, Has<Bloom>), With<SliceCamera>>,
) {
    if profile.as_deref() != Some(&Profile::Desktop) {
        return;
    }
    let night = atmosphere.is_night();
    for (camera, bloom) in &cameras {
        if night && !bloom {
            commands.entity(camera).insert(Bloom::NATURAL);
        } else if !night && bloom {
            commands.entity(camera).remove::<Bloom>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;

    #[test]
    fn the_day_puts_the_sun_up_at_noon_and_down_at_midnight() {
        assert!((sun_elevation(12.0) - 0.95).abs() < 1e-6);
        assert!((sun_elevation(0.0) + 0.95).abs() < 1e-6);
        assert!(sun_elevation(6.0).abs() < 1e-6);
        assert!(sun_elevation(18.0).abs() < 1e-6);
        // East at dawn, south at noon, west at dusk.
        let toward = |hour: f32| atmosphere_at(hour, 0.0).sun_direction();
        assert!(toward(6.5).x > 0.9);
        assert!(toward(12.0).z < -0.5 && toward(12.0).x.abs() < 1e-4);
        assert!(toward(17.5).x < -0.9);

        let mut day = DayCycle::default();
        let start = day.hour;
        let (mut elapsed, mut last) = (0.0_f64, day.hour);
        for _ in 0..8 * 60 * 60 {
            day.advance(1.0 / 60.0);
            elapsed += f64::from((day.hour - last).rem_euclid(24.0));
            last = day.hour;
        }
        assert!(
            (elapsed - 24.0).abs() < 1.0 / 60.0,
            "eight minutes ran {elapsed} h"
        );
        assert!(((day.hour - start + 12.0).rem_euclid(24.0) - 12.0).abs() < 1.0 / 60.0);

        let mut paused = DayCycle {
            running: false,
            ..DayCycle::default()
        };
        paused.advance(60.0);
        assert!((paused.hour - 10.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_clock_counts_days_across_midnight() {
        let mut day = DayCycle {
            hour: 23.5,
            ..DayCycle::default()
        };
        assert_eq!(day.day, 1);
        // An hour of game time is 20 s of real time at eight minutes a day.
        day.advance(20.0);
        assert_eq!(day.day, 2);
        assert!((day.hour - 0.5).abs() < 1e-4, "{}", day.hour);
        day.shift(-1.0);
        assert_eq!(day.day, 1);
        assert!((day.hour - 23.5).abs() < 1e-4, "{}", day.hour);
        day.shift(-24.0 * 3.0);
        assert_eq!(day.day, 1, "never before the first day");
        // Three midnights on.
        day.shift(49.0);
        assert_eq!(day.day, 4);
        assert!((day.hour - 0.5).abs() < 1e-4, "{}", day.hour);
    }

    #[test]
    fn the_storm_steps_its_weather_in_sixteenths() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_secs_f64(1.0 / 60.0),
            ))
            .insert_resource(ButtonInput::<KeyCode>::default())
            .add_plugins(plugin);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyR);
        let (mut wetness, mut wind) = (
            *app.world().resource::<AshlarWetness>(),
            *app.world().resource::<AshlarWind>(),
        );
        assert_eq!(wetness, AshlarWetness::dry());
        let mut writes: Vec<(f32, AshlarWetness)> = Vec::new();
        for _ in 0..25 * 60 {
            app.update();
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .clear();
            let now = app.world().resource::<Time>().elapsed_secs();
            let (next_wetness, next_wind) = (
                *app.world().resource::<AshlarWetness>(),
                *app.world().resource::<AshlarWind>(),
            );
            assert_eq!(
                next_wetness != wetness,
                next_wind != wind,
                "wetness and wind changed on different frames at {now} s"
            );
            if next_wetness != wetness {
                writes.push((now, next_wetness));
            }
            (wetness, wind) = (next_wetness, next_wind);
        }
        assert!(writes.len() <= 17, "{} writes", writes.len());
        assert!(writes.len() >= 16, "the storm never arrived: {writes:?}");
        for pair in writes.windows(2) {
            assert!(pair[1].0 - pair[0].0 >= SHORTEST_WRITE - 1e-4, "{pair:?}");
        }
        for (_, written) in &writes {
            let on_a_step = (0..=STORM_STEPS)
                .any(|k| *written == wetness_at(f32::from(k) / f32::from(STORM_STEPS)));
            assert!(on_a_step, "{written:?} is not a sixteenth of the storm");
        }
        assert_eq!(writes.last().map(|w| w.1), Some(AshlarWetness::rainstorm()));
        assert_eq!(wind, wind_at(1.0));
    }
}
