//! Fatigue: jumps spend it and standing recovers it.
//!
//! A jump spends [`JUMP_COST`] when it leaves the ground, never on the press,
//! and [`write_gate`](super::write_gate) refuses `Space` once less than that
//! is left. Running is the default gait, so it costs nothing; it only
//! recovers slower than standing or walking. Nothing recovers in the air, and
//! a rest recovers on its own terms ([`rest`](super::rest)).
use bevy::prelude::*;

use super::{FATIGUE_MAX, Fatigue, JUMP_COST, Panel, PlaySet, Resting, Say};
use crate::colliders::{Player, WalkerGate};

/// Fatigue a second recovered standing or walking on the ground.
pub const RECOVER_STILL: f32 = 6.0;

/// Fatigue a second recovered running on the ground.
pub const RECOVER_RUN: f32 = 3.0;

/// Seconds between two "too winded" lines.
pub const WINDED_EVERY: f64 = 2.0;

/// Registers the spend, the recovery and the refused jump's line.
pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (
            spend_and_recover.in_set(PlaySet::Tick),
            winded.in_set(PlaySet::Act),
        ),
    );
}

/// Take a jump's cost when the walker's last step jumped, and recover while
/// it stands on the ground: slower at a run, not at all while resting.
pub fn spend_and_recover(
    time: Res<Time>,
    resting: Res<Resting>,
    players: Query<&Player>,
    mut fatigue: ResMut<Fatigue>,
) {
    let Some(player) = players.iter().next() else {
        return;
    };
    let walker = &player.walker;
    let mut value = fatigue.value;
    if walker.events.jumped {
        value -= JUMP_COST;
    }
    if walker.grounded && !resting.0 && !player.flying {
        let speed = Vec3::new(walker.velocity.x, 0.0, walker.velocity.z).length();
        let running = speed > player.settings.walk_speed + 0.1;
        let rate = if running { RECOVER_RUN } else { RECOVER_STILL };
        value += rate * time.delta_secs();
    }
    fatigue.set_if_neq(Fatigue {
        value: value.clamp(0.0, FATIGUE_MAX),
    });
}

/// Say so when `Space` is refused for fatigue, at most once every
/// [`WINDED_EVERY`] seconds.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn winded(
    time: Res<Time>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    gate: Option<Res<WalkerGate>>,
    panel: Res<Panel>,
    players: Query<&Player>,
    mut said: Local<Option<f64>>,
    mut say: MessageWriter<Say>,
) {
    let space = keys
        .as_ref()
        .is_some_and(|keys| keys.just_pressed(KeyCode::Space));
    let refused = gate.is_some_and(|gate| !gate.jump && !gate.frozen);
    let in_control = players
        .iter()
        .any(|player| player.controlled && !player.flying);
    if !(space && refused && in_control && panel.0.is_none()) {
        return;
    }
    let now = time.elapsed_secs_f64();
    if said.is_none_or(|at| now - at >= WINDED_EVERY) {
        *said = Some(now);
        say.write(Say("You are too winded to jump.".to_owned()));
    }
}
