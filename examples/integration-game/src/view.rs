//! Camera feel: what the eye does on top of the walker's position.
//!
//! The walker's eye is fixed to its feet, so every riser it steps up and
//! every stair it follows down moves the camera in one frame. [`apply_view`]
//! takes that jolt out and puts back the few movements a body makes:
//!
//! - **Step smoothing.** A step's lift becomes an offset the eye glides out
//!   of over about [`STEP_SMOOTHING`] seconds, so a stair is a slope to the
//!   eye and not a staircase of pops.
//! - **Landing dip.** A landing at [`LAND_DIP_FROM`] m/s or faster dips the
//!   eye by [`LAND_DIP_PER_MS`] a metre a second, at most [`LAND_DIP_MOST`],
//!   and lifts it back.
//! - **Head bob.** A small footfall dip and a smaller sway, at a stride
//!   that lengthens with speed. `B` turns it off and on ([`ViewFeel::bob`]).
//! - **Strike kick.** A [`Kick`] pitches the view down and lets it come back
//!   over [`KICK_RECOVERY`] seconds.
//!
//! It runs after [`drive_walker`](crate::colliders::drive_walker), which
//! writes the camera's transform from the walker every frame, and adds to
//! that. `Player::camera` stays the walker's eye, verbatim. Every effect is
//! off, and its state forgotten, while the player is not controlled or is
//! flying: the loading screen and every still see the plain eye.
//!
//! [`aim_focus`] then points the lens: its focus is what the crosshair's ray
//! meets, and while the player is not in control, as in a still, focus and
//! metering jump to where they are going instead of easing there.
//!
//! There is no sound. [`Footfall`] is written on every footfall, for an audio
//! module to hang a step on later.
use std::f32::consts::{E, PI, TAU};

use ashlar_bevy::film::{AshlarFocus, AshlarLensSettle};
use bevy::prelude::*;

use crate::{
    SliceCamera,
    colliders::{Collisions, Player},
};

/// How far the crosshair's focus ray reaches, metres; past it the lens
/// focuses on the far distance.
pub const FOCUS_REACH: f32 = 80.0;

/// Seconds the eye takes to glide out of a step's lift, as a time constant.
pub const STEP_SMOOTHING: f32 = 0.06;

/// The most the eye lags the feet after steps, metres.
pub const STEP_LAG_MOST: f32 = 0.45;

/// How far under the capsule's crown the eye stays when a step down leaves
/// it trailing high, metres: the camera's near plane. Above the crown the eye
/// could sit inside a lintel the capsule clears, and the crosshair's ray would
/// start inside it.
pub const CROWN_CLEARANCE: f32 = 0.1;

/// The slowest landing that dips the eye, metres a second.
pub const LAND_DIP_FROM: f32 = 2.0;

/// Metres the eye dips for each metre a second of a landing.
pub const LAND_DIP_PER_MS: f32 = 0.012;

/// The deepest landing dip, metres.
pub const LAND_DIP_MOST: f32 = 0.10;

/// Seconds from a landing to the bottom of its dip.
pub const LAND_DIP_PEAK: f32 = 0.07;

/// Metres of footfall dip for each metre a second of speed.
pub const BOB_PER_MS: f32 = 0.007;

/// The deepest footfall dip, metres.
pub const BOB_MOST: f32 = 0.035;

/// The sway to either side, as a share of the dip.
pub const BOB_SWAY: f32 = 0.4;

/// Seconds the bob takes to come in or go out.
pub const BOB_FADE: f32 = 0.15;

/// The slowest walker that takes steps, metres a second.
pub const BOB_FROM: f32 = 0.2;

/// Seconds a kick takes to come back, as a time constant.
pub const KICK_RECOVERY: f32 = 0.07;

/// The length of a stride at `speed` metres a second: 1.15 m at a walk and
/// 1.75 m at a run.
#[must_use]
pub fn step_length(speed: f32) -> f32 {
    0.75 + 0.2 * speed
}

/// What the player has chosen for the view.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewFeel {
    /// Whether the head bobs.
    pub bob: bool,
}

impl Default for ViewFeel {
    fn default() -> Self {
        Self { bob: true }
    }
}

/// A jolt to the view: a strike landing.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct Kick {
    /// Radians the view pitches down.
    pub pitch: f32,
}

/// A foot came down.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct Footfall {
    /// Metres a second the walker was moving.
    pub speed: f32,
}

/// What the view carries from frame to frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewState {
    /// Metres the eye lags the feet after a step, up or down.
    pub offset: f32,
    /// The last landing dip's depth, metres.
    pub dip: f32,
    /// Seconds since the landing.
    pub dip_age: f32,
    /// Strides taken; the fraction is how far into the stride in hand.
    pub phase: f32,
    /// The bob's depth now, metres, eased toward what the speed asks for.
    pub bob: f32,
    /// Radians the view is pitched down by kicks.
    pub kick: f32,
}

/// Registers the view's feel, its messages and [`apply_view`].
pub fn plugin(app: &mut App) {
    app.init_resource::<ViewFeel>()
        .add_message::<Kick>()
        .add_message::<Footfall>()
        .add_systems(
            Update,
            (apply_view, aim_focus)
                .chain()
                .after(crate::colliders::drive_walker),
        );
}

/// Write [`AshlarFocus::distance`] from the crosshair's ray against
/// [`Collisions`], shapes and terrain, [`FOCUS_REACH`] on a miss; and put
/// [`AshlarLensSettle`] on the camera while no player is controlled or one is
/// flying, so a still or a cut does not open on a focus still easing in.
///
/// What the player is using, and so holds in focus, is the play layer's to
/// write in [`AshlarFocus::hold`]; with the play layer gone, the focus is the
/// crosshair's.
pub fn aim_focus(
    mut commands: Commands,
    collisions: Option<Res<Collisions>>,
    players: Query<&Player>,
    mut cameras: Query<
        (Entity, &Transform, &mut AshlarFocus, Has<AshlarLensSettle>),
        With<SliceCamera>,
    >,
) {
    let settle = players
        .iter()
        .any(|player| !player.controlled || player.flying);
    for (camera, eye, mut focus, settled) in &mut cameras {
        let distance = collisions
            .as_ref()
            .and_then(|c| c.0.cast_ray(eye.translation, *eye.forward(), FOCUS_REACH))
            .map_or(FOCUS_REACH, |hit| hit.distance);
        if (focus.distance - distance).abs() > 1e-3 {
            focus.distance = distance;
        }
        if settle && !settled {
            commands.entity(camera).insert(AshlarLensSettle);
        } else if !settle && settled {
            commands.entity(camera).remove::<AshlarLensSettle>();
        }
    }
}

/// The landing dip `age` seconds after a landing that dips `size` metres:
/// down to `size` at [`LAND_DIP_PEAK`] and back, smoothly.
#[must_use]
pub fn dip_at(size: f32, age: f32) -> f32 {
    let x = age / LAND_DIP_PEAK;
    -size * x * E.powf(1.0 - x)
}

/// Add the step smoothing, the landing dip, the bob and the kick to the
/// camera's transform, which `drive_walker` has just written.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn apply_view(
    time: Res<Time>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut feel: ResMut<ViewFeel>,
    mut kicks: MessageReader<Kick>,
    mut footfalls: MessageWriter<Footfall>,
    players: Query<&Player>,
    mut cameras: Query<&mut Transform, With<SliceCamera>>,
    mut state: Local<ViewState>,
) {
    if keys
        .as_ref()
        .is_some_and(|keys| keys.just_pressed(KeyCode::KeyB))
    {
        feel.bob = !feel.bob;
    }
    let kicked: f32 = kicks.read().map(|kick| kick.pitch).sum();
    let Some(player) = players.iter().next() else {
        return;
    };
    if !player.controlled || player.flying {
        *state = ViewState::default();
        return;
    }
    let dt = time.delta_secs();
    let walker = &player.walker;
    let events = walker.events;

    state.offset -= events.stepped;
    state.offset *= (-dt / STEP_SMOOTHING).exp();
    // Going up the eye lags low, which is always clear; going down it lags
    // high, and only as far as the crown allows.
    let headroom = (player.settings.height - player.settings.eye - CROWN_CLEARANCE).max(0.0);
    state.offset = state
        .offset
        .clamp(-STEP_LAG_MOST, headroom.min(STEP_LAG_MOST));

    if let Some(speed) = events.landed
        && speed >= LAND_DIP_FROM
    {
        state.dip = (LAND_DIP_PER_MS * speed).min(LAND_DIP_MOST);
        state.dip_age = 0.0;
    } else {
        state.dip_age += dt;
    }
    if state.dip_age > 8.0 * LAND_DIP_PEAK {
        state.dip = 0.0;
    }
    let dip = dip_at(state.dip, state.dip_age);

    let speed = Vec3::new(walker.velocity.x, 0.0, walker.velocity.z).length();
    let striding = walker.grounded && speed >= BOB_FROM;
    if striding {
        let before = state.phase;
        state.phase += speed * dt / step_length(speed);
        if state.phase.floor() > before.floor() {
            footfalls.write(Footfall { speed });
        }
        // Two strides is the sway's whole period.
        state.phase = state.phase.rem_euclid(2.0);
    }
    let wanted = if striding && feel.bob {
        (BOB_PER_MS * speed).min(BOB_MOST)
    } else {
        0.0
    };
    // Three time constants to the fade, so it is all but there after it.
    state.bob += (wanted - state.bob) * (1.0 - (-3.0 * dt / BOB_FADE).exp());
    let fall = -state.bob * (1.0 - (TAU * state.phase).cos()) * 0.5;
    let sway = state.bob * BOB_SWAY * (PI * state.phase).sin();

    state.kick += kicked;
    state.kick *= (-dt / KICK_RECOVERY).exp();

    for mut camera in &mut cameras {
        let right = camera.rotation * Vec3::X;
        let flat = Vec3::new(right.x, 0.0, right.z).normalize_or_zero();
        camera.translation += Vec3::Y * (state.offset + dip + fall) + flat * sway;
        camera.rotation *= Quat::from_rotation_x(-state.kick);
    }
}

#[cfg(test)]
mod tests {
    use ashlar_bevy::{ashlar::prop::PropCollider, prelude::AshlarBroken};
    use bevy::{
        math::{Affine3A, DVec3},
        time::TimeUpdateStrategy,
    };

    use super::*;
    use crate::{
        colliders::{self, Collisions, WalkerGate},
        walk::{CollisionWorld, Shape},
    };

    /// A flat field, and a 0.18 m kerb from x = 2 on.
    fn kerbed() -> CollisionWorld {
        let mut world = CollisionWorld::new();
        world.add_prop_collider(
            1,
            &PropCollider::HeightField {
                origin: DVec3::new(-32.0, 0.0, -32.0),
                cell_size: [1.0, 1.0],
                cols: 65,
                rows: 65,
                heights: vec![0.0; 65 * 65],
            },
            Affine3A::IDENTITY,
            0.75,
        );
        let (min, max) = (Vec3::new(2.0, 0.0, -5.0), Vec3::new(20.0, 0.18, 5.0));
        let corners: Vec<Vec3> = (0..8)
            .map(|c| {
                Vec3::new(
                    if c & 1 == 0 { min.x } else { max.x },
                    if c & 2 == 0 { min.y } else { max.y },
                    if c & 4 == 0 { min.z } else { max.z },
                )
            })
            .collect();
        world.add(2, Shape::Points(corners.into()));
        world
    }

    /// The walker's and the view's systems at 60 Hz, a player facing east on
    /// [`kerbed`] and its camera. Answers the app and the two entities.
    fn app() -> (App, Entity, Entity) {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_secs_f64(1.0 / 60.0),
            ))
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<AshlarBroken>()
            .add_plugins((colliders::plugin, plugin))
            .insert_resource(Collisions(kerbed()))
            .insert_resource(ViewFeel { bob: false });
        let mut player = Player::at([0.0, 0.0], -std::f32::consts::FRAC_PI_2);
        player.landing = None;
        let player = app.world_mut().spawn((player, Transform::default())).id();
        let camera = app
            .world_mut()
            .spawn((SliceCamera, Transform::default()))
            .id();
        for _ in 0..30 {
            app.update();
        }
        (app, player, camera)
    }

    fn keys(app: &mut App) -> Mut<'_, ButtonInput<KeyCode>> {
        app.world_mut().resource_mut::<ButtonInput<KeyCode>>()
    }

    fn walker(app: &App, player: Entity) -> crate::walk::Walker {
        app.world()
            .get::<Player>(player)
            .expect("the player")
            .walker
    }

    #[test]
    fn the_eye_glides_up_a_kerb_and_the_space_bar_jumps() {
        let (mut app, player, camera) = app();
        assert!(walker(&app, player).grounded);
        keys(&mut app).press(KeyCode::KeyW);
        let (mut feet_rise, mut eye_rise) = (0.0f32, 0.0f32);
        let mut last = (
            walker(&app, player).feet.y,
            app.world()
                .get::<Transform>(camera)
                .expect("camera")
                .translation
                .y,
        );
        for _ in 0..90 {
            app.update();
            let feet = walker(&app, player).feet.y;
            let eye = app
                .world()
                .get::<Transform>(camera)
                .expect("camera")
                .translation
                .y;
            feet_rise = feet_rise.max(feet - last.0);
            eye_rise = eye_rise.max(eye - last.1);
            last = (feet, eye);
        }
        let on_kerb = walker(&app, player);
        assert!(
            on_kerb.feet.x > 2.5 && (on_kerb.feet.y - 0.18).abs() < 0.02,
            "{}",
            on_kerb.feet
        );
        assert!(feet_rise > 0.12, "the feet rose {feet_rise} m in a frame");
        assert!(
            eye_rise < 0.06,
            "the eye rose {eye_rise} m in a frame, the feet {feet_rise} m"
        );
        keys(&mut app).release(KeyCode::KeyW);
        for _ in 0..30 {
            app.update();
        }

        // Space jumps, unless the gate says no; a frozen gate holds the walker.
        keys(&mut app).press(KeyCode::Space);
        app.update();
        assert!(walker(&app, player).velocity.y > 4.0, "Space did not jump");
        // No input plugin runs here to clear a press after its frame.
        keys(&mut app).release(KeyCode::Space);
        keys(&mut app).clear();
        for _ in 0..60 {
            app.update();
        }
        assert!(walker(&app, player).grounded);
        app.insert_resource(WalkerGate {
            frozen: false,
            jump: false,
        });
        keys(&mut app).press(KeyCode::Space);
        app.update();
        assert!(
            walker(&app, player).velocity.y <= 0.0,
            "a closed gate jumped"
        );
        keys(&mut app).release(KeyCode::Space);
        keys(&mut app).clear();
        app.insert_resource(WalkerGate {
            frozen: true,
            jump: true,
        });
        let before = walker(&app, player).feet;
        keys(&mut app).press(KeyCode::KeyW);
        for _ in 0..30 {
            app.update();
        }
        assert!(
            walker(&app, player).feet.distance(before) < 1e-4,
            "a frozen walker moved from {before} to {}",
            walker(&app, player).feet
        );
    }

    /// A snap down a flight: the walker reports each step's drop as a
    /// negative `stepped`, and the eye, trailing high, stays under the
    /// capsule's crown less the near plane.
    #[test]
    fn stepping_down_the_eye_stays_under_the_crown() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_secs_f64(1.0 / 60.0),
            ))
            .add_plugins(plugin)
            .insert_resource(ViewFeel { bob: false });
        let player = app.world_mut().spawn(Player::at([0.0, 0.0], 0.0)).id();
        let camera = app
            .world_mut()
            .spawn((SliceCamera, Transform::default()))
            .id();
        let settings = app
            .world()
            .get::<Player>(player)
            .expect("the player")
            .settings;
        let headroom = settings.height - settings.eye - CROWN_CLEARANCE;
        // Six 0.18 m steps down, one every eight frames, and the glide after.
        // Only the view runs, so the camera starts each frame at zero and ends
        // it at the view's offset.
        let (mut highest, mut lowest) = (f32::MIN, f32::MAX);
        for frame in 0..90 {
            let stepped = if frame % 8 == 0 && frame < 48 {
                -0.18
            } else {
                0.0
            };
            app.world_mut()
                .get_mut::<Player>(player)
                .expect("the player")
                .walker
                .events
                .stepped = stepped;
            app.world_mut()
                .get_mut::<Transform>(camera)
                .expect("camera")
                .translation = Vec3::ZERO;
            app.update();
            let offset = app
                .world()
                .get::<Transform>(camera)
                .expect("camera")
                .translation
                .y;
            highest = highest.max(offset);
            lowest = lowest.min(offset);
        }
        assert!(highest > 0.01, "a step down lags the eye high: {highest}");
        assert!(lowest >= -1e-6, "nothing here lowers the eye: {lowest}");
        assert!(
            highest <= headroom + 1e-4,
            "the eye trailed {highest} m high, over the crown's {headroom} m"
        );
    }
}
