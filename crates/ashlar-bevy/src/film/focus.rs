//! Where the lens focuses, and how fast it gets there.
//!
//! The game writes [`AshlarFocus`] each frame: the distance to what the middle
//! of the view meets, and the distance to what the player is using, if
//! anything. The lens follows the first slowly, as an eye settles, and the
//! second quickly, so the thing in hand is sharp almost at once. A camera with
//! [`AshlarLensSettle`](super::AshlarLensSettle) jumps instead.

use bevy::prelude::*;

/// Where the lens focuses, written by the game each frame.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct AshlarFocus {
    /// Metres to what the middle of the view meets.
    pub distance: f32,
    /// Metres to what the player is using. It wins over `distance` and is
    /// reached faster, with a time constant of [`HOLD_SECONDS`], so what the
    /// player picks up is soft for about a fifth of a second and sharp after.
    pub hold: Option<f32>,
}

impl Default for AshlarFocus {
    /// Ten metres, Bevy's own default focus, and nothing held.
    fn default() -> Self {
        Self {
            distance: 10.0,
            hold: None,
        }
    }
}

/// The time constant the focus follows `distance` with, seconds.
pub const FOCUS_SECONDS: f32 = 0.25;
/// The time constant it follows `hold` with, seconds.
pub const HOLD_SECONDS: f32 = 0.08;
/// The nearest the lens focuses, metres.
pub const NEAREST_FOCUS: f32 = 0.35;
/// What is farther counts as this far, metres: `DepthOfField::max_depth`.
pub const FARTHEST_FOCUS: f32 = 400.0;

impl AshlarFocus {
    /// The distance the lens is headed for, clamped to what it can focus on,
    /// and the time constant it gets there with.
    pub(crate) fn target(&self) -> (f32, f32) {
        let (distance, seconds) = match self.hold {
            Some(hold) => (hold, HOLD_SECONDS),
            None => (self.distance, FOCUS_SECONDS),
        };
        let distance = if distance.is_finite() {
            distance
        } else {
            FARTHEST_FOCUS
        };
        (distance.clamp(NEAREST_FOCUS, FARTHEST_FOCUS), seconds)
    }
}

/// The focal distance a lens at `current` reaches after `seconds` on its way
/// to `focus`: an exponential ease, or the target itself when `settle` is set
/// or the lens has never focused.
pub(crate) fn eased(current: Option<f32>, focus: &AshlarFocus, seconds: f32, settle: bool) -> f32 {
    let (target, constant) = focus.target();
    match current {
        Some(current) if !settle && current.is_finite() => {
            let share = 1.0 - (-seconds.max(0.0) / constant).exp();
            (current + (target - current) * share).clamp(NEAREST_FOCUS, FARTHEST_FOCUS)
        }
        _ => target,
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "values carried exactly")]
mod tests {
    use super::*;

    #[test]
    fn the_ease_is_a_time_constant() {
        let focus = AshlarFocus {
            distance: 12.0,
            hold: None,
        };
        let after = eased(Some(2.0), &focus, FOCUS_SECONDS, false);
        let share = (after - 2.0) / 10.0;
        assert!((share - (1.0 - (-1.0f32).exp())).abs() < 1e-5, "{share}");
        assert_eq!(eased(Some(2.0), &focus, 0.016, true), 12.0);
        assert_eq!(eased(None, &focus, 0.016, false), 12.0);
    }

    #[test]
    fn the_target_is_clamped_and_the_hold_wins() {
        let near = AshlarFocus {
            distance: 0.01,
            hold: None,
        };
        assert_eq!(near.target(), (NEAREST_FOCUS, FOCUS_SECONDS));
        let far = AshlarFocus {
            distance: f32::INFINITY,
            hold: None,
        };
        assert_eq!(far.target(), (FARTHEST_FOCUS, FOCUS_SECONDS));
        let held = AshlarFocus {
            distance: 30.0,
            hold: Some(0.8),
        };
        assert_eq!(held.target(), (0.8, HOLD_SECONDS));
    }
}
