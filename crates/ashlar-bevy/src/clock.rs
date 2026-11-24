//! The clock ashlar's own motion steps by.
//!
//! Particles, the film's grain and a game's flicker all move with time, and a
//! still has to catch them in the same place on every run. Bevy's clocks do not
//! promise that: a frame takes as long as it takes, and a capture that waited a
//! few more frames for loading would see a different moment. [`AshlarClock`]
//! counts fixed steps of [`AshlarClock::STEP_SECONDS`] instead, taken from
//! `Time<Virtual>`, so a paused game holds it, and a still holds it outright.
//!
//! A frame takes as many whole steps as the virtual time it covered holds, and
//! carries the rest. A long frame takes at most
//! [`AshlarClock::MAX_STEPS_PER_FRAME`] and drops what is left over, so a hitch
//! slows the simulation for a moment rather than making the next frame longer.
//!
//! [`AshlarClock::settle`] is how a still is taken: on the first frame the
//! particle simulation can run, the clock restarts at zero, every emitter is
//! cleared, everything takes that many steps at once, and the clock holds.
//! Two runs that settle the same number of steps then draw the same particles
//! and the same grain, however long each took to load.
//!
//! [`AshlarClockPlugin`] ticks the clock in `First`, after Bevy's time, and
//! copies it into the render world. [`AshlarPlugin`](crate::baked::AshlarPlugin)
//! adds it.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use bevy::{
    prelude::*,
    render::{
        RenderApp,
        extract_resource::{ExtractResource, ExtractResourcePlugin},
    },
    time::TimeSystems,
};

/// Steps in a second, exactly, for [`AshlarClock::seconds`].
const STEPS_PER_SECOND: f64 = 60.0;

/// The clock ashlar's own motion steps by: particles, the film's grain, and a
/// game's flicker if it reads it. Fixed steps of `STEP_SECONDS`, taken from
/// `Time<Virtual>`, so a paused game holds it, and a still can hold it.
#[derive(Resource, ExtractResource, Clone, Copy, Debug, PartialEq)]
#[extract_app(RenderApp)]
pub struct AshlarClock {
    /// Steps taken since the app started, or since the last settle.
    steps: u64,
    /// The steps the current frame took.
    this_frame: u32,
    /// Virtual seconds not yet spent on a step.
    carry: f32,
    /// Whether the clock is stopped.
    held: bool,
    /// A settle waiting for the simulation, with its step count.
    settle: Option<u32>,
    /// Whether the current frame is the one a settle ran in.
    settled: bool,
}

impl Default for AshlarClock {
    /// Running, with nothing taken.
    fn default() -> Self {
        Self {
            steps: 0,
            this_frame: 0,
            carry: 0.0,
            held: false,
            settle: None,
            settled: false,
        }
    }
}

impl AshlarClock {
    /// The length of one step, in seconds.
    pub const STEP_SECONDS: f32 = 1.0 / 60.0;
    /// Steps a frame may take at most; the rest of a long frame is dropped,
    /// so a hitch never runs the simulation into a spiral.
    pub const MAX_STEPS_PER_FRAME: u32 = 4;

    /// Steps taken since the app started, or since the last settle.
    #[must_use]
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// `steps() × STEP_SECONDS`, in f64: a sixtieth of a second each, exactly.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "a step count below 2^53, which f64 holds exactly"
    )]
    pub fn seconds(&self) -> f64 {
        self.steps as f64 / STEPS_PER_SECOND
    }

    /// The steps this frame took.
    #[must_use]
    pub fn steps_this_frame(&self) -> u32 {
        self.this_frame
    }

    /// Whether the clock is stopped, by [`hold`](Self::hold) or after a settle.
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.held
    }

    /// Stop stepping.
    pub fn hold(&mut self) {
        self.held = true;
    }

    /// Step with `Time<Virtual>` again.
    pub fn run(&mut self) {
        self.held = false;
        self.carry = 0.0;
    }

    /// For a still: on the first frame the particle simulation can run, clear
    /// every emitter, take `steps` steps at once, and hold.
    ///
    /// The clock restarts at zero for it, so [`steps`](Self::steps) reads
    /// `steps` afterwards, whatever it read before.
    pub fn settle(&mut self, steps: u32) {
        self.settle = Some(steps);
    }

    /// Whether a `settle` is still waiting to run.
    #[must_use]
    pub fn is_settling(&self) -> bool {
        self.settle.is_some()
    }

    /// Whether this frame is the one a settle ran in: every emitter was
    /// cleared before this frame's steps.
    #[must_use]
    pub fn settled_this_frame(&self) -> bool {
        self.settled
    }

    /// One frame of `seconds` of virtual time. `ready` says whether the
    /// particle simulation can run, which is what a settle waits for.
    pub(crate) fn advance(&mut self, seconds: f32, ready: bool) {
        self.settled = false;
        if let Some(steps) = self.settle
            && ready
        {
            self.settle = None;
            self.steps = u64::from(steps);
            self.this_frame = steps;
            self.carry = 0.0;
            self.held = true;
            self.settled = true;
            return;
        }
        if self.held {
            self.this_frame = 0;
            return;
        }
        self.carry += seconds.max(0.0);
        let whole = (self.carry / Self::STEP_SECONDS).floor();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a non-negative whole number of steps, clamped below"
        )]
        let wanted = whole.min(1.0e6) as u32;
        if wanted > Self::MAX_STEPS_PER_FRAME {
            self.this_frame = Self::MAX_STEPS_PER_FRAME;
            self.carry = 0.0;
        } else {
            self.this_frame = wanted;
            self.carry = (self.carry - whole * Self::STEP_SECONDS).max(0.0);
        }
        self.steps += u64::from(self.this_frame);
    }
}

/// Whether the particle simulation can run yet: the render world sets it once
/// its compute pipeline has compiled. Without it (no renderer) a settle runs
/// on its first frame.
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct SimulationReady(pub(crate) Arc<AtomicBool>);

impl SimulationReady {
    pub(crate) fn is_ready(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Ticks the clock in `First`. Added by `AshlarPlugin`.
#[derive(Clone, Copy, Debug, Default)]
pub struct AshlarClockPlugin;

impl Plugin for AshlarClockPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<ClockTicking>() {
            return;
        }
        app.init_resource::<ClockTicking>()
            .init_resource::<AshlarClock>()
            .add_systems(First, tick_clock.after(TimeSystems));
        if app.get_sub_app(RenderApp).is_some() {
            app.add_plugins(ExtractResourcePlugin::<AshlarClock>::default());
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

/// Marks an app whose clock is already ticked, so a second plugin adds nothing.
#[derive(Resource, Default)]
struct ClockTicking;

#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn tick_clock(
    time: Res<Time<Virtual>>,
    ready: Option<Res<SimulationReady>>,
    mut clock: ResMut<AshlarClock>,
) {
    let ready = ready.is_none_or(|ready| ready.is_ready());
    clock.advance(time.delta_secs(), ready);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::time::TimeUpdateStrategy;

    use super::*;

    #[test]
    fn the_clock_takes_fixed_steps_and_drops_a_long_frame() {
        let mut clock = AshlarClock::default();
        clock.advance(0.1, true);
        assert_eq!(
            clock.steps_this_frame(),
            4,
            "a 0.1 s frame takes four steps"
        );
        assert_eq!(clock.steps(), 4);
        clock.advance(0.0, true);
        assert_eq!(
            clock.steps_this_frame(),
            0,
            "the two steps past the fourth were dropped, not carried"
        );
        // Three frames of half a step take one step between them, on the
        // second, and carry the rest.
        clock.advance(AshlarClock::STEP_SECONDS * 0.5, true);
        assert_eq!(clock.steps_this_frame(), 0);
        clock.advance(AshlarClock::STEP_SECONDS * 0.6, true);
        assert_eq!(clock.steps_this_frame(), 1);
        clock.advance(AshlarClock::STEP_SECONDS * 0.5, true);
        assert_eq!(clock.steps_this_frame(), 0);
        assert_eq!(clock.steps(), 5);
        assert!((clock.seconds() - 5.0 / 60.0).abs() < 1e-9);
    }

    #[test]
    fn a_held_clock_takes_none() {
        let mut clock = AshlarClock::default();
        clock.advance(0.05, true);
        let before = clock.steps();
        clock.hold();
        assert!(clock.is_held());
        for _ in 0..10 {
            clock.advance(0.05, true);
            assert_eq!(clock.steps_this_frame(), 0);
        }
        assert_eq!(clock.steps(), before);
        clock.run();
        clock.advance(AshlarClock::STEP_SECONDS * 2.5, true);
        assert_eq!(clock.steps_this_frame(), 2);
    }

    #[test]
    fn settle_runs_once_then_holds() {
        let mut clock = AshlarClock::default();
        clock.advance(0.05, true);
        clock.settle(360);
        assert!(clock.is_settling());
        clock.advance(0.016, false);
        assert!(
            clock.is_settling(),
            "a settle waits for the simulation to be ready"
        );
        assert!(!clock.settled_this_frame());
        clock.advance(0.016, true);
        assert!(!clock.is_settling());
        assert!(clock.settled_this_frame());
        assert_eq!(clock.steps_this_frame(), 360);
        assert_eq!(clock.steps(), 360, "a settle restarts the clock");
        assert!(clock.is_held());
        clock.advance(0.5, true);
        assert!(!clock.settled_this_frame());
        assert_eq!(clock.steps_this_frame(), 0);
        assert_eq!(clock.steps(), 360);
    }

    #[test]
    fn a_paused_virtual_time_holds_the_clock() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                50,
            )))
            .add_plugins(AshlarClockPlugin)
            .add_plugins(AshlarClockPlugin);
        for _ in 0..4 {
            app.update();
        }
        let running = app.world().resource::<AshlarClock>().steps();
        assert!(running > 0, "the clock steps while virtual time runs");
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        for _ in 0..4 {
            app.update();
        }
        let clock = app.world().resource::<AshlarClock>();
        assert_eq!(clock.steps(), running, "a paused game holds the clock");
        assert_eq!(clock.steps_this_frame(), 0);
    }
}
