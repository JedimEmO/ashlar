//! What a browser's page asks for: the options in its query string.
//!
//! A browser has no command line, so a link carries what `main.rs` reads from
//! one natively:
//!
//! ```text
//! ?place=station&look=paint
//! ?shot=green&hour=21&storm=1
//! ```
//!
//! | Key | Does |
//! | --- | --- |
//! | `place` | `settlement`, `station` or `metropolis` |
//! | `look` | The look to start in: `plain`, `soft`, `heavy` or `paint` |
//! | `tier` | `browser`, the default in a browser, or `desktop`; see [`crate::tier`] |
//! | `panel` | `0` leaves the panel of [`crate::panel`] out |
//! | `inside` | `0` starts the station in its docking collar, as the game does; a page starts past the airlock |
//! | `scatter` | `0` draws the settlement without its grass and understory |
//! | `water` | `0` draws water through the surface shader |
//! | `shot` | Stand where a tour's still is taken, at its hour, the day held |
//! | `at`, `yaw`, `pitch`, `hour`, `storm` | Or stand at `X,Z`, facing degrees, at an hour, in a storm (`1`) |
//!
//! A key the game does not know is ignored, as is a value it cannot read: a
//! link somebody pasted with a tracking parameter still opens.
//!
//! [`Stand`] is the last two rows natively too. `--shot green` or `--hour 21`
//! without `--screenshot` opens the window there.
use bevy::prelude::*;

use crate::{
    Options,
    capture::Shot,
    colliders::Player,
    look::Looks,
    place::Place,
    sky::{DayCycle, Weather},
    tier::Tier,
};

/// `text` with its `%XX` escapes and `+` read back.
fn unescaped(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = |at: usize| {
            bytes
                .get(at)
                .and_then(|byte| char::from(*byte).to_digit(16))
                .and_then(|digit| u8::try_from(digit).ok())
        };
        match (bytes[index], hex(index + 1), hex(index + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(high * 16 + low);
                index += 3;
            }
            (b'+', ..) => {
                out.push(b' ');
                index += 1;
            }
            (byte, ..) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The options a page's query string asks for, `search` with or without its
/// `?`, over the browser's defaults.
#[must_use]
pub fn options(search: &str) -> Options {
    let mut options = Options {
        place: Place::from_build(),
        // A visitor has not come for the airlock.
        inside: true,
        ..Options::default()
    };
    let mut stand: Option<Shot> = None;
    let pairs: Vec<(String, String)> = search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (unescaped(key), unescaped(value)))
        .collect();
    // The place first, wherever the link names it: a shot placed by hand
    // starts from the place's spawn.
    for (_, value) in pairs.iter().filter(|(key, _)| key == "place") {
        options.place = Place::parse(value).unwrap_or(options.place);
    }
    for (key, value) in pairs {
        let number = value.trim().parse::<f32>().ok();
        match key.as_str() {
            "look" => options.look = Some(value),
            "tier" => options.tier = Tier::parse(&value).or(options.tier),
            "panel" => options.panel = value.trim() != "0",
            "inside" => options.inside = value.trim() != "0",
            "scatter" => options.scatter = value.trim() != "0",
            "water" => options.water = value.trim() != "0",
            "shot" => stand = Shot::named(&value).or(stand),
            "at" | "yaw" | "pitch" | "hour" | "storm" => {
                let shot = stand.get_or_insert_with(|| Shot::spawn_in(options.place));
                let at: Vec<f32> = value
                    .split(',')
                    .filter_map(|part| part.trim().parse().ok())
                    .collect();
                match (key.as_str(), number, at.as_slice()) {
                    ("at", _, [x, z]) => shot.at = [*x, *z],
                    ("yaw", Some(degrees), _) => shot.yaw = degrees.to_radians(),
                    ("pitch", Some(degrees), _) => shot.pitch = degrees.to_radians(),
                    ("hour", Some(hour), _) => shot.hour = hour.rem_euclid(24.0),
                    ("storm", Some(level), _) => shot.storm = level >= 0.5,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    options.shot = stand;
    options
}

/// Where a run in a window starts, when it was asked to start somewhere: a
/// shot's place, direction, hour and weather, with the day held there.
#[derive(Resource, Clone, Debug)]
pub struct Stand(pub Shot);

/// Where a run in a window starts when it skips the place's way in
/// ([`Place::inside`]): the feet's world `[x, z]` and the yaw. The day runs
/// on, as it does from the spawn.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct Arrive {
    /// World `[x, z]` of the feet.
    pub at: [f32; 2],
    /// Radians about `+Y`.
    pub yaw: f32,
}

/// Registers [`Stand`]'s and [`Arrive`]'s systems; `main.rs` inserts the
/// resources.
pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (
            stand.run_if(resource_exists::<Stand>),
            arrive.run_if(resource_exists::<Arrive>),
        ),
    );
}

/// Put the player where [`Arrive`] says, once there is one, on the place's
/// deck where it has one.
fn arrive(
    mut commands: Commands,
    arrive: Res<Arrive>,
    place: Option<Res<Place>>,
    mut players: Query<&mut Player>,
) {
    let deck = place.and_then(|place| place.spawn().2);
    let mut placed = false;
    for mut player in &mut players {
        player.place(arrive.at, arrive.yaw, 0.0, 0.5);
        player.land_at = deck;
        placed = true;
    }
    if placed {
        commands.remove_resource::<Arrive>();
    }
}

/// Put the player where [`Stand`] says, once there is one, and hold the day
/// at its hour. The player lands as a still's does, when the ground under
/// the place has arrived.
fn stand(
    mut commands: Commands,
    stand: Res<Stand>,
    mut players: Query<&mut Player>,
    mut day: ResMut<DayCycle>,
    mut weather: ResMut<Weather>,
    looks: Option<ResMut<Looks>>,
) {
    let shot = &stand.0;
    let mut placed = false;
    for mut player in &mut players {
        player.place(shot.at, shot.yaw, shot.pitch, shot.drop);
        player.lift = shot.lift;
        player.land_at = shot.height;
        if let Some(eye) = shot.eye {
            player.flying = true;
            player.flight = Vec3::from_array(eye);
        }
        placed = true;
    }
    if !placed {
        return;
    }
    *day = DayCycle {
        hour: shot.hour,
        running: false,
        ..*day
    };
    *weather = Weather::settled(shot.storm);
    if let (Some(name), Some(mut looks)) = (&shot.look, looks)
        && looks.look().name != name
    {
        looks.select(name);
    }
    commands.remove_resource::<Stand>();
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "numbers read back as they were written")]
mod tests {
    use super::*;

    #[test]
    fn an_empty_query_is_the_defaults_with_the_panel() {
        let options = options("");
        assert_eq!(options.place, Place::from_build());
        assert!(options.look.is_none() && options.shot.is_none() && options.tier.is_none());
        assert!(options.panel && options.inside);
        // The grass and the understory are drawn unless a link says not to.
        assert!(options.scatter);
        assert!(!options.headless());
    }

    #[test]
    fn a_link_names_the_place_the_look_and_the_tier() {
        let options = options("?place=station&look=paint&tier=desktop&panel=0");
        assert_eq!(options.place, Place::Station);
        assert_eq!(options.look.as_deref(), Some("paint"));
        assert_eq!(options.tier, Some(Tier::Desktop));
        assert!(!options.panel);
        assert!(!super::options("?inside=0").inside);
        assert!(!super::options("?scatter=0").scatter);
        assert!(super::options("?scatter=1&look=paint").scatter);
    }

    #[test]
    fn a_link_stands_the_player_somewhere() {
        let named = options("shot=green").shot.expect("a tour shot");
        assert_eq!(named.name, "green");
        let placed = options("?at=41%2C63&yaw=90&hour=21&storm=1")
            .shot
            .expect("a shot placed by hand");
        assert_eq!(placed.at, [41.0, 63.0]);
        assert!((placed.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(placed.hour, 21.0);
        assert!(placed.storm);
        // In the station a shot placed by hand stands on its deck.
        let station = options("place=station&hour=3")
            .shot
            .expect("a shot placed by hand");
        assert_eq!(station.at, Place::Station.spawn().0);
        assert_eq!(station.height, Place::Station.spawn().2);
    }

    #[test]
    fn what_it_cannot_read_is_ignored() {
        let options = options("?utm_source=x&place=moon&tier=phone&hour=noon&look");
        assert_eq!(options.place, Place::from_build());
        assert!(options.tier.is_none());
        assert_eq!(
            options.shot.expect("the hour key makes a shot").hour,
            Shot::spawn().hour
        );
    }
}
