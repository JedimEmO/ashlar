//! Rest: hold `Z` and the day runs on while fatigue fills.
//!
//! A rest starts on the ground, standing all but still, with no panel open.
//! While it lasts the walker is frozen through the gate, the clock runs at
//! [`REST_RATE`] game hours a real second whether or not the day is paused,
//! and fatigue fills by [`REST_PER_HOUR`] a game hour. Letting go of `Z` ends
//! it. The storm keeps real time.
use bevy::prelude::*;

use super::{FATIGUE_MAX, Fatigue, Panel, PlaySet, Resting, Say};
use crate::{colliders::Player, sky::DayCycle};

/// Fatigue a game hour of rest restores: four hours fill the bar.
pub const REST_PER_HOUR: f32 = 25.0;

/// Game hours a real second of rest: twenty times the day's own pace, so
/// noon to night is a ten-second time-lapse.
pub const REST_RATE: f32 = 1.0;

/// The fastest a walker may be moving to start a rest, metres a second.
pub const REST_STILLER_THAN: f32 = 0.2;

/// Registers the rest key.
pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        rest.in_set(PlaySet::Tick)
            .before(super::fatigue::spend_and_recover),
    );
}

/// Start, keep or end a rest from `Z`, and move the clock and fatigue while it
/// lasts.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn rest(
    time: Res<Time>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    panel: Res<Panel>,
    players: Query<&Player>,
    mut resting: ResMut<Resting>,
    mut fatigue: ResMut<Fatigue>,
    day: Option<ResMut<DayCycle>>,
    mut say: MessageWriter<Say>,
) {
    let held = keys
        .as_ref()
        .is_some_and(|keys| keys.pressed(KeyCode::KeyZ));
    let Some(player) = players
        .iter()
        .next()
        .filter(|player| player.controlled && !player.flying)
    else {
        resting.set_if_neq(Resting(false));
        return;
    };
    if !held {
        resting.set_if_neq(Resting(false));
        return;
    }
    if !resting.0 {
        if panel.0.is_some() {
            return;
        }
        let walker = &player.walker;
        let speed = Vec3::new(walker.velocity.x, 0.0, walker.velocity.z).length();
        let why = if !walker.grounded {
            Some("You cannot rest in the air.")
        } else if speed >= REST_STILLER_THAN {
            Some("You cannot rest while moving.")
        } else {
            None
        };
        if let Some(why) = why {
            if keys
                .as_ref()
                .is_some_and(|keys| keys.just_pressed(KeyCode::KeyZ))
            {
                say.write(Say(why.to_owned()));
            }
            return;
        }
        resting.0 = true;
    }
    let hours = REST_RATE * time.delta_secs();
    if let Some(mut day) = day {
        day.shift(hours);
    }
    fatigue.value = (fatigue.value + REST_PER_HOUR * hours).min(FATIGUE_MAX);
}
