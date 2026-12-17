//! Driving a person: one component that says where they are and what they are doing.
//!
//! Something decides what a person does: a plan of their day, a scene, a fight, a game's
//! own rules. We call it a driver. Each frame a driver writes a [`PersonDrive`] on the
//! person's root: where their feet are, which way they face, whether they are seen,
//! the clip they are in and how far into it, a clip they are leaving, and a point to
//! look at. [`DrivePlugin`] turns that into the root's `Transform`, its `Visibility` and
//! the [`PersonAnimation`] that poses them.
//!
//! A driver can also put a hand somewhere, with a [`PersonReach`] beside the drive: the
//! arm is bent so the hand's grip goes to a point in the world, over the clip's pose.
//!
//! The library knows no driver. It has no idea of a day, a village or a task.
//!
//! Two drivers must not write one person in the same frame. [`Claims`] says whose
//! turn it is: something that takes a person over claims them with a priority, writes
//! while it holds the top claim, and releases them when it is done. A person's
//! everyday driver writes while nobody claims them at all.

use std::{borrow::Cow, f32::consts::TAU};

use bevy::prelude::*;

use crate::{AnimatePeople, Leaving, PersonAnimation, PersonBuild, PersonClips, anim::Side};

/// How far a head turns to either side to look at something, radians.
pub const HEAD_TURN: f32 = 1.05;
/// How far it tips up or down, radians.
pub const HEAD_TIP: f32 = 0.35;
/// How far to either side a point may be and still be looked at, radians: a right angle
/// and a little. Between [`HEAD_TURN`] and this the look lets go by degrees.
const LOOK_ASIDE: f32 = 1.75;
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

/// Where a driver puts one of a person's hands: the point the hand's grip goes to, and
/// how far it goes there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// The point, in the world.
    pub at: Vec3,
    /// 0 leaves the hand where the clip has it, 1 puts its grip at the point, and in
    /// between the arm turns that share of the way.
    pub weight: f32,
}

/// The hands a driver puts somewhere this frame, on the person's root.
///
/// At street detail the arm is bent, shoulder to wrist, so the hand's grip socket goes to
/// the point; the elbow stays on the side the clip has it, and the hand keeps its turn on
/// the forearm. A point further off than the arm is long has the arm straight toward it.
/// Past street detail, and for a person with no measured skeleton, the clip has the hands.
///
/// The weight is the driver's to ease in and out: the library puts the hand exactly as far
/// as it says, each frame.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct PersonReach {
    /// The right hand's reach, if it reaches.
    pub right: Option<Reach>,
    /// The left hand's.
    pub left: Option<Reach>,
}

impl PersonReach {
    /// The reach of the hand on `side`.
    #[must_use]
    pub const fn hand(&self, side: Side) -> Option<Reach> {
        match side {
            Side::Right => self.right,
            Side::Left => self.left,
        }
    }

    /// Puts the hand on `side` at `reach`, or lets it go with `None`.
    pub const fn set(&mut self, side: Side, reach: Option<Reach>) {
        match side {
            Side::Right => self.right = reach,
            Side::Left => self.left = reach,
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
    /// again at the new priority, and is then the later of any as strong.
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

/// The systems that drive people, in `Update`, in this order and all before
/// [`AnimatePeople`].
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrivePeople {
    /// Drivers that take people over, a staged scene, claim and release them here, so an
    /// everyday driver sees this frame's claims when it writes.
    Claim,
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
            (DrivePeople::Claim, DrivePeople::Write, DrivePeople::Apply)
                .chain()
                .before(AnimatePeople),
        )
        .add_systems(Update, apply_drives.in_set(DrivePeople::Apply));
    }
}

/// How a person at `feet` with their eyes `eyes` metres above them, facing by `facing`,
/// turns their head towards `look`: to their left and downward, in radians. Nothing when
/// the point is far off or behind them.
#[must_use]
pub fn head_turn(feet: Vec3, eyes: f32, facing: Quat, look: LookAt) -> Vec2 {
    let (turn, hold) = turn_to(feet, eyes, facing, look);
    turn * hold
}

/// The turn that brings a head all the way round to `look`, as [`head_turn`] has it, and
/// how far the look has taken hold of the person, from 0 to 1: all of it near and before
/// them, none of it far off or behind.
fn turn_to(feet: Vec3, eyes: f32, facing: Quat, look: LookAt) -> (Vec2, f32) {
    let to = facing.inverse() * (look.at - (feet + Vec3::Y * eyes));
    let distance = to.length();
    if !distance.is_finite() || distance < 0.2 {
        return (Vec2::ZERO, 0.0);
    }
    let near = if distance <= look.near {
        1.0
    } else {
        let span = (look.far - look.near).max(1e-4);
        ((look.far - distance) / span).clamp(0.0, 1.0)
    };
    // A person faces `+Z`, and their left is `+X`.
    let aside = to.x.atan2(to.z);
    // Past what a neck turns, the look lets go by degrees and is gone at a right angle
    // and a little.
    let reach = ((LOOK_ASIDE - aside.abs()) / (LOOK_ASIDE - HEAD_TURN)).clamp(0.0, 1.0);
    let weight = near * near * (3.0 - 2.0 * near) * reach;
    let down = -(to.y / distance).clamp(-1.0, 1.0).asin();
    (
        Vec2::new(
            aside.clamp(-HEAD_TURN, HEAD_TURN),
            down.clamp(-HEAD_TIP, HEAD_TIP),
        ),
        weight,
    )
}

/// Puts each driven person where their drive has them, and in its clip. One who was
/// drawn last frame, stands a stride from it and is driven up or down by a step's height
/// goes up or down to it at [`STEP_RATE`]. Their head turns to the look from the eyes of
/// their [`PersonBuild`], and since the look is at a point, the face comes round to it
/// whichever way their clip turns them: [`PersonAnimation::look_over_clip`] is how far
/// the look has taken hold.
///
/// A value is written only when it differs from what is there, so a person standing
/// still marks nothing as changed; any difference at all is written.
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
        Option<&PersonBuild>,
    )>,
) {
    let rise = time.map_or(f32::INFINITY, |time| STEP_RATE * time.delta_secs());
    for (drive, mut transform, mut visibility, animation, clips, build) in &mut people {
        if !drive.seen {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        let was = transform.translation;
        let walked = *visibility != Visibility::Hidden
            && was.xz().distance(drive.at.xz()) < PUT
            && (was.y - drive.at.y).abs() < LEAP;
        visibility.set_if_neq(Visibility::Inherited);
        let mut at = drive.at;
        if walked {
            at.y = was.y + (drive.at.y - was.y).clamp(-rise, rise);
        }
        let facing = Quat::from_rotation_y(drive.facing.x.atan2(drive.facing.y).rem_euclid(TAU));
        if transform.translation != at {
            transform.translation = at;
        }
        if transform.rotation != facing {
            transform.rotation = facing;
        }
        let Some(mut animation) = animation else {
            continue;
        };
        let eyes = PersonBuild::or_person(build).eyes;
        let (turn, hold) = drive
            .look
            .map_or((Vec2::ZERO, 0.0), |look| turn_to(at, eyes, facing, look));
        let look = turn * hold;
        if animation.look != look {
            animation.look = look;
        }
        if animation.look_over_clip.to_bits() != hold.to_bits() {
            animation.look_over_clip = hold;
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
        // At rest the breath and the blinks run on the animation's own clock.
        let playing = time.is_none();
        if animation.playing != playing {
            animation.playing = playing;
        }
        if let Some(time) = time
            && animation.time.to_bits() != time.to_bits()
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
        let eyes = PersonBuild::PERSON.eyes;
        let before = head_turn(feet, eyes, facing, near(Vec3::new(0.6, eyes, 1.5)));
        assert!(before.x > 0.2, "to their left: {before}");
        let behind = head_turn(feet, eyes, facing, near(Vec3::new(0.0, eyes, -1.5)));
        assert!(
            behind.length() < 1e-3,
            "nobody turns their head right round"
        );
        let far = head_turn(feet, eyes, facing, near(Vec3::new(0.0, eyes, 9.0)));
        assert_eq!(far, Vec2::ZERO);
        let always = head_turn(
            feet,
            eyes,
            facing,
            LookAt::always(Vec3::new(4.0, eyes, 9.0)),
        );
        assert!(always.x > 0.3, "a look from any distance: {always}");
        // A point straight overhead is a look up as far as a head tips, not a NaN.
        let zenith = head_turn(
            feet,
            eyes,
            facing,
            LookAt::always(Vec3::new(0.0, eyes + 5.0, 0.0)),
        );
        assert!(zenith.x.is_finite() && zenith.y.is_finite());
    }

    #[test]
    fn a_short_person_looks_up_at_what_a_tall_one_sees_level() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let face = Vec3::new(0.0, 1.6, 1.5);
        let person = |world: &mut World, build: Option<PersonBuild>| {
            let mut person = world.spawn((
                PersonDrive {
                    seen: true,
                    look: Some(LookAt::always(face)),
                    ..default()
                },
                Transform::default(),
                Visibility::Inherited,
                PersonAnimation::default(),
            ));
            if let Some(build) = build {
                person.insert(build);
            }
            person.id()
        };
        let child = person(
            &mut world,
            Some(PersonBuild {
                eyes: 1.0,
                ..PersonBuild::PERSON
            }),
        );
        let tall = person(
            &mut world,
            Some(PersonBuild {
                eyes: 1.6,
                ..PersonBuild::PERSON
            }),
        );
        let unmeasured = person(&mut world, None);
        world
            .run_system_once(apply_drives)
            .expect("the system runs");
        let look = |person: Entity| world.get::<PersonAnimation>(person).expect("posed").look;
        let hold = |person: Entity| {
            world
                .get::<PersonAnimation>(person)
                .expect("posed")
                .look_over_clip
        };
        assert!(
            (hold(tall) - 1.0).abs() < 1e-6,
            "a look at a point before them has all of them: {}",
            hold(tall)
        );
        assert!(look(child).y < -0.3, "up: {}", look(child));
        assert!(look(tall).y.abs() < 1e-5, "level: {}", look(tall));
        assert!(
            (look(unmeasured).y
                - head_turn(Vec3::ZERO, 1.55, Quat::IDENTITY, LookAt::always(face)).y)
                .abs()
                < 1e-6,
            "by the library's old eyes: {}",
            look(unmeasured)
        );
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
    fn a_turn_too_small_for_any_deadband_still_reaches_the_transform() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        let person = world
            .spawn((
                PersonDrive {
                    seen: true,
                    ..default()
                },
                Transform::default(),
                Visibility::Inherited,
            ))
            .id();
        for frame in 1..=20u8 {
            // A tenth of a milliradian a frame.
            let yaw = f32::from(frame) * 1e-4;
            world.get_mut::<PersonDrive>(person).expect("driven").facing =
                Vec2::new(yaw.sin(), yaw.cos());
            world
                .run_system_once(apply_drives)
                .expect("the system runs");
            let rotation = world.get::<Transform>(person).expect("placed").rotation;
            assert!(
                (rotation.to_euler(EulerRot::YXZ).0 - yaw).abs() < 2e-6,
                "frame {frame}: {rotation}"
            );
        }
    }

    #[test]
    fn the_strongest_claim_drives_and_of_two_as_strong_the_later() {
        let mut claims = Claims::default();
        assert!(claims.drives("plan"), "nobody claims them");
        claims.claim("storm", 5);
        assert!(!claims.drives("plan"));
        claims.claim("scene", 5);
        assert!(claims.holds("scene"));
        // A claim made again is the later one.
        claims.claim("storm", 5);
        assert!(claims.holds("storm"));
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
