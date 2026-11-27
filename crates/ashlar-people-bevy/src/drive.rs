//! Driving a person: one component that says where they are and what they are doing.
//!
//! Something decides what a person does: a plan of their day, a scene, a fight, a game's
//! own rules. We call it a driver. Each frame a driver writes a [`PersonDrive`] on the
//! person's root: where their feet are, which way they face, whether they are seen,
//! the clip they are in and how far into it, a clip they are leaving, and a point to
//! look at. [`DrivePlugin`] turns that into the root's `Transform`, its `Visibility` and
//! the [`PersonAnimation`] that poses them.
//!
//! The library knows no driver. It has no idea of a day, a village or a task.
//!
//! Two drivers must not write one person in the same frame. [`Claims`] says whose
//! turn it is: something that takes a person over claims them with a priority, writes
//! while it holds the top claim, and releases them when it is done. A person's
//! everyday driver writes while nobody claims them at all.

use std::{borrow::Cow, f32::consts::TAU};

use bevy::prelude::*;

use crate::{AnimatePeople, Leaving, PersonAnimation, PersonClips};

/// The height of a person's eyes above their feet, near enough, metres.
pub const EYES: f32 = 1.55;
/// How far a head turns to either side to look at something, radians.
pub const HEAD_TURN: f32 = 1.05;
/// How far it tips up or down, radians.
pub const HEAD_TIP: f32 = 0.35;
/// How fast a person's feet go up or down a step a driver puts them over, metres a
/// second: a driver's ground can rise by a doorstep's height between two frames, and
/// the body does not leap it.
pub const STEP_RATE: f32 = 2.0;
/// A person moved further than this in a frame was put there, and is not eased up or
/// down to it, metres.
const PUT: f32 = 1.0;
/// Nor is one driven further up or down than this in a frame: no step is so high, and a
/// driver that did not know the ground and then does moves a person by more, metres.
const LEAP: f32 = 0.75;

/// What a person's body is doing, in terms the library can animate.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Motion {
    /// Standing at rest, breathing and blinking, with no clip.
    #[default]
    Rest,
    /// A clip that travels, as far into it as the person has walked since they set
    /// out. The clip's own speed turns the metres into time, so the feet hold the ground
    /// however fast the walk goes.
    Travel {
        /// The clip's name in the person's [`PersonClips`].
        clip: String,
        /// Metres walked since the clip began.
        metres: f32,
    },
    /// A clip on the clock.
    Play {
        /// The clip's name in the person's [`PersonClips`].
        clip: String,
        /// Seconds into it.
        time: f32,
    },
}

/// A point a person turns their head to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookAt {
    /// The point, in the world.
    pub at: Vec3,
    /// Within this many metres of the person's eyes the head turns all the way.
    pub near: f32,
    /// Beyond this many it does not turn at all. In between it turns by degrees.
    pub far: f32,
}

impl LookAt {
    /// A look at `at` from whatever distance.
    #[must_use]
    pub const fn always(at: Vec3) -> Self {
        Self {
            at,
            near: f32::INFINITY,
            far: f32::INFINITY,
        }
    }
}

/// What a driver says of a person this frame, on the person's root.
///
/// [`DrivePlugin`] applies it in [`DrivePeople::Apply`]. A person who is not `seen` is
/// hidden, and nothing else of the drive is applied: their transform and their pose stay
/// as they were.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct PersonDrive {
    /// Where their feet are, in the world.
    pub at: Vec3,
    /// Which way they face on the ground, as world `[x, z]`. A person faces `+Z` in their
    /// own space.
    pub facing: Vec2,
    /// Whether they are drawn.
    pub seen: bool,
    /// What their body is doing.
    pub motion: Motion,
    /// The clip they are changing out of, if they are.
    pub leaving: Option<Leaving>,
    /// What they turn their head to, if anything.
    pub look: Option<LookAt>,
}

impl Default for PersonDrive {
    fn default() -> Self {
        Self {
            at: Vec3::ZERO,
            facing: Vec2::Y,
            seen: false,
            motion: Motion::Rest,
            leaving: None,
            look: None,
        }
    }
}

/// One claim on a person: who made it, and how strong it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    /// The driver that made it: "cutscene", "storm".
    pub by: Cow<'static, str>,
    /// The higher, the stronger. Of two claims as strong, the later wins.
    pub priority: i32,
}

/// Who may drive a person, on the person's root.
///
/// A driver that takes a person over [`claim`](Self::claim)s them, writes their
/// [`PersonDrive`] while it [`holds`](Self::holds) the top claim, and
/// [`release`](Self::release)s them when it is done. The person's everyday driver writes
/// when nobody claims them at all, which [`drives`](Self::drives) says, and can tell
/// from the claims when to let go and when to pick them up again.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Claims(Vec<Claim>);

impl Claims {
    /// Claims the person for `by` at `priority`. A claim `by` already holds is made
    /// again at the new priority.
    pub fn claim(&mut self, by: impl Into<Cow<'static, str>>, priority: i32) {
        let by = by.into();
        self.0.retain(|claim| claim.by != by);
        self.0.push(Claim { by, priority });
    }

    /// Takes back `by`'s claim. Whether it held one.
    pub fn release(&mut self, by: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|claim| claim.by != by);
        self.0.len() != before
    }

    /// The claim that drives the person: the strongest, and of two as strong the later.
    #[must_use]
    pub fn top(&self) -> Option<&Claim> {
        self.0
            .iter()
            .enumerate()
            .max_by_key(|(order, claim)| (claim.priority, *order))
            .map(|(_, claim)| claim)
    }

    /// Whether `by` holds the top claim.
    #[must_use]
    pub fn holds(&self, by: &str) -> bool {
        self.top().is_some_and(|claim| claim.by == by)
    }

    /// Whether `by` may write the person's drive: nobody claims them, or `by` holds the
    /// top claim.
    #[must_use]
    pub fn drives(&self, by: &str) -> bool {
        self.top().is_none_or(|claim| claim.by == by)
    }

    /// Every claim, in the order made.
    pub fn iter(&self) -> impl Iterator<Item = &Claim> {
        self.0.iter()
    }
}

/// The systems that drive people, in `Update`, both before [`AnimatePeople`].
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrivePeople {
    /// Drivers write each person's [`PersonDrive`] here.
    Write,
    /// The library applies every drive here.
    Apply,
}

/// Applies each person's [`PersonDrive`]. [`AshlarPeoplePlugin`](crate::AshlarPeoplePlugin)
/// adds it; a test or a tool without a renderer can add it alone.
#[derive(Default)]
pub struct DrivePlugin;

impl Plugin for DrivePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (DrivePeople::Write, DrivePeople::Apply)
                .chain()
                .before(AnimatePeople),
        )
        .add_systems(Update, apply_drives.in_set(DrivePeople::Apply));
    }
}

/// How a person at `feet`, facing by `facing`, turns their head towards `look`: to their
/// left and downward, in radians. Nothing when the point is far off or behind them.
#[must_use]
pub fn head_turn(feet: Vec3, facing: Quat, look: LookAt) -> Vec2 {
    let to = facing.inverse() * (look.at - (feet + Vec3::Y * EYES));
    let distance = to.length();
    if distance < 0.2 {
        return Vec2::ZERO;
    }
    let near = if distance <= look.near {
        1.0
    } else {
        ((look.far - distance) / (look.far - look.near)).clamp(0.0, 1.0)
    };
    // A person faces `+Z`, and their left is `+X`.
    let aside = to.x.atan2(to.z);
    // Past what a neck turns, the look lets go by degrees and is gone at a right angle
    // and a little.
    let reach = ((1.75 - aside.abs()) / (1.75 - HEAD_TURN)).clamp(0.0, 1.0);
    let weight = near * near * (3.0 - 2.0 * near) * reach;
    let down = -(to.y / distance).asin();
    Vec2::new(
        aside.clamp(-HEAD_TURN, HEAD_TURN),
        down.clamp(-HEAD_TIP, HEAD_TIP),
    ) * weight
}

/// Puts each driven person where their drive has them, and in its clip. One who was
/// drawn last frame, stands a stride from it and is driven up or down by a step's height
/// goes up or down to it at [`STEP_RATE`].
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
fn apply_drives(
    time: Option<Res<Time>>,
    mut people: Query<(
        &PersonDrive,
        &mut Transform,
        &mut Visibility,
        Option<&mut PersonAnimation>,
        Option<&PersonClips>,
    )>,
) {
    let rise = time.map_or(f32::INFINITY, |time| STEP_RATE * time.delta_secs());
    for (drive, mut transform, mut visibility, animation, clips) in &mut people {
        if !drive.seen {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        let was = transform.translation;
        let walked = *visibility != Visibility::Hidden
            && was.xz().distance(drive.at.xz()) < PUT
            && (was.y - drive.at.y).abs() < LEAP;
        visibility.set_if_neq(Visibility::Inherited);
        transform.translation = drive.at;
        if walked {
            transform.translation.y = was.y + (drive.at.y - was.y).clamp(-rise, rise);
        }
        transform.rotation =
            Quat::from_rotation_y(drive.facing.x.atan2(drive.facing.y).rem_euclid(TAU));
        let Some(mut animation) = animation else {
            continue;
        };
        animation.look = drive.look.map_or(Vec2::ZERO, |look| {
            head_turn(transform.translation, transform.rotation, look)
        });
        let (clip, time) = match &drive.motion {
            Motion::Rest => (None, None),
            Motion::Travel { clip, metres } => {
                let speed = clips
                    .and_then(|clips| clips.0.get(clip))
                    .map_or(0.0, |clip| clip.speed);
                let time = if speed > 1e-3 {
                    metres / speed
                } else {
                    *metres
                };
                (Some(clip.as_str()), Some(time))
            }
            Motion::Play { clip, time } => (Some(clip.as_str()), Some(*time)),
        };
        if animation.clip.as_deref() != clip {
            animation.clip = clip.map(ToOwned::to_owned);
        }
        // At rest the breath and the blinks run on the animation's own clock.
        animation.playing = time.is_none();
        if let Some(time) = time {
            animation.time = time;
        }
        if animation.leaving != drive.leaving {
            animation.leaving.clone_from(&drive.leaving);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_looks_at_what_is_before_them_and_not_at_what_is_behind() {
        let near = |at: Vec3| LookAt {
            at,
            near: 2.0,
            far: 3.2,
        };
        let feet = Vec3::ZERO;
        let facing = Quat::IDENTITY;
        let before = head_turn(feet, facing, near(Vec3::new(0.6, EYES, 1.5)));
        assert!(before.x > 0.2, "to their left: {before}");
        let behind = head_turn(feet, facing, near(Vec3::new(0.0, EYES, -1.5)));
        assert!(
            behind.length() < 1e-3,
            "nobody turns their head right round"
        );
        let far = head_turn(feet, facing, near(Vec3::new(0.0, EYES, 9.0)));
        assert_eq!(far, Vec2::ZERO);
        let always = head_turn(feet, facing, LookAt::always(Vec3::new(4.0, EYES, 9.0)));
        assert!(always.x > 0.3, "a look from any distance: {always}");
    }

    #[test]
    fn a_person_driven_up_a_step_goes_up_it_and_one_put_elsewhere_is_put_there() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_secs_f32(1.0 / 60.0));
        world.insert_resource(time);
        let person = world
            .spawn((
                PersonDrive {
                    at: Vec3::new(0.0, 0.26, 0.04),
                    seen: true,
                    ..default()
                },
                Transform::default(),
                Visibility::Inherited,
            ))
            .id();
        world
            .run_system_once(apply_drives)
            .expect("the system runs");
        let up = world.get::<Transform>(person).expect("placed").translation;
        assert!(
            (up.y - STEP_RATE / 60.0).abs() < 1e-5,
            "a step is gone up over frames: {up}"
        );
        world.get_mut::<PersonDrive>(person).expect("driven").at = Vec3::new(9.0, 2.0, 0.0);
        world
            .run_system_once(apply_drives)
            .expect("the system runs");
        let put = world.get::<Transform>(person).expect("placed").translation;
        assert_eq!(
            put,
            Vec3::new(9.0, 2.0, 0.0),
            "one put somewhere is put there"
        );
        // A driver that put them at a height it made up, and then at the ground's, moves
        // them by more than a step where they stand: they are put there, not raised.
        world.get_mut::<PersonDrive>(person).expect("driven").at = Vec3::new(9.0, 5.3, 0.0);
        world
            .run_system_once(apply_drives)
            .expect("the system runs");
        let put = world.get::<Transform>(person).expect("placed").translation;
        assert!(
            (put.y - 5.3).abs() < 1e-6,
            "a drive three metres up is not a step"
        );
    }

    #[test]
    fn the_strongest_claim_drives_and_of_two_as_strong_the_later() {
        let mut claims = Claims::default();
        assert!(claims.drives("plan"), "nobody claims them");
        claims.claim("storm", 5);
        assert!(!claims.drives("plan"));
        claims.claim("scene", 5);
        assert!(claims.holds("scene"));
        claims.claim("storm", 9);
        assert!(claims.holds("storm"));
        assert!(claims.release("storm"));
        assert!(!claims.release("storm"));
        assert!(claims.holds("scene"));
        claims.release("scene");
        assert!(claims.drives("plan") && claims.top().is_none());
    }
}
