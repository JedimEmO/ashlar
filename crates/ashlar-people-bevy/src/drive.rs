//! Driving a person: one component that says where they are and what they are doing.

use std::{borrow::Cow, f32::consts::TAU};

use bevy::prelude::*;

use crate::{AnimatePeople, Leaving, PersonAnimation, PersonClips};

/// The height of a person's eyes above their feet, near enough, metres.
pub const EYES: f32 = 1.55;
/// How far a head turns to either side to look at something, radians.
pub const HEAD_TURN: f32 = 1.05;
/// How far it tips up or down, radians.
pub const HEAD_TIP: f32 = 0.35;
/// How fast a person's feet go up or down a step a driver puts them over, metres a second.
pub const STEP_RATE: f32 = 2.0;
const PUT: f32 = 1.0;
const LEAP: f32 = 0.75;

/// What a person's body is doing, in terms the library can animate.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Motion {
    /// Standing at rest, breathing and blinking, with no clip.
    #[default]
    Rest,
    /// A clip that travels, as far into it as the person has walked since they set out.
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

/// A point a person turns their eyes and head to.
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
    /// What they turn their eyes and head to, if anything.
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
    /// The driver that made it: `"cutscene"`, `"storm"`.
    pub by: Cow<'static, str>,
    /// The higher, the stronger. Of two claims as strong, the later wins.
    pub priority: i32,
}

/// Who may drive a person, on the person's root.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Claims(Vec<Claim>);

impl Claims {
    /// Claims the person for `by` at `priority`.
    ///
    /// Re-claiming at the same priority when already present does NOT bump tie-break order
    /// unless the priority actually changed (preventing two equal-priority drivers calling
    /// `claim()` every frame from ping-ponging control).
    pub fn claim(&mut self, by: impl Into<Cow<'static, str>>, priority: i32) {
        let by = by.into();
        if let Some(existing) = self.0.iter().find(|claim| claim.by == by)
            && existing.priority == priority
        {
            return;
        }
        self.0.retain(|claim| claim.by != by);
        self.0.push(Claim { by, priority });
    }

    /// Takes back `by`'s claim. Returns whether it held one.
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

    /// Whether `by` may write the person's drive: nobody claims them, or `by` holds the top.
    #[must_use]
    pub fn drives(&self, by: &str) -> bool {
        self.top().is_none_or(|claim| claim.by == by)
    }

    /// Every claim, in the order made.
    pub fn iter(&self) -> impl Iterator<Item = &Claim> {
        self.0.iter()
    }
}

/// The systems that drive people, in `Update`, all before [`AnimatePeople`].
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrivePeople {
    /// Higher-priority drivers (such as staged scenes) claim or release people and write
    /// their drives first so everyday drivers observe updated claims on the very same frame.
    Claim,
    /// Everyday drivers write each person's [`PersonDrive`] here.
    Write,
    /// The library applies every drive here.
    Apply,
}

/// Applies each person's [`PersonDrive`].
#[derive(Default)]
pub struct DrivePlugin;

impl Plugin for DrivePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (DrivePeople::Claim, DrivePeople::Write, DrivePeople::Apply)
                .chain()
                .before(AnimatePeople),
        )
        .add_systems(Update, apply_drives.in_set(DrivePeople::Apply));
    }
}

/// How a person at `feet`, facing by `facing`, turns their head towards `look`: to their
/// left and downward, in radians. Clamps `asin` input to `[-1, 1]` to prevent NaNs.
#[must_use]
pub fn head_turn(feet: Vec3, facing: Quat, look: LookAt) -> Vec2 {
    let to = facing.inverse() * (look.at - (feet + Vec3::Y * EYES));
    let distance = to.length();
    if !distance.is_finite() || distance < 0.2 {
        return Vec2::ZERO;
    }
    let near = if distance <= look.near {
        1.0
    } else {
        let span = (look.far - look.near).max(1e-4);
        ((look.far - distance) / span).clamp(0.0, 1.0)
    };
    let aside = to.x.atan2(to.z);
    let reach = ((1.75 - aside.abs()) / (1.75 - HEAD_TURN)).clamp(0.0, 1.0);
    let weight = near * near * (3.0 - 2.0 * near) * reach;
    let down = -(to.y / distance).clamp(-1.0, 1.0).asin();
    Vec2::new(
        aside.clamp(-HEAD_TURN, HEAD_TURN),
        down.clamp(-HEAD_TIP, HEAD_TIP),
    ) * weight
}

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
        let mut target_pos = drive.at;
        if walked {
            target_pos.y = was.y + (drive.at.y - was.y).clamp(-rise, rise);
        }
        let target_rot =
            Quat::from_rotation_y(drive.facing.x.atan2(drive.facing.y).rem_euclid(TAU));
        // Guard Transform writes so stationary characters never trigger change detection.
        if transform.translation.distance_squared(target_pos) > 1e-10 {
            transform.translation = target_pos;
        }
        if transform.rotation.dot(target_rot).abs() < 0.999_999 {
            transform.rotation = target_rot;
        }
        let Some(mut animation) = animation else {
            continue;
        };
        let target_look = drive
            .look
            .map_or(Vec2::ZERO, |look| head_turn(target_pos, target_rot, look));
        if animation.look.distance_squared(target_look) > 1e-10 {
            animation.look = target_look;
        }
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
        let want_playing = time.is_none();
        if animation.playing != want_playing {
            animation.playing = want_playing;
        }
        if let Some(time) = time
            && (animation.time - time).abs() > 1e-7
        {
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
        // Straight overhead must never produce NaN via asin.
        let zenith = head_turn(
            feet,
            facing,
            LookAt::always(Vec3::new(0.0, EYES + 5.0, 0.0)),
        );
        assert!(zenith.x.is_finite() && zenith.y.is_finite());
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
        // Re-claiming at same priority preserves tie-break stability.
        claims.claim("storm", 5);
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
