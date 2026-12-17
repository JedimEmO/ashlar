//! What hangs loose from a person's bones and swings behind them: hair, a hem, soft flesh.
//!
//! A cooked body says what of it hangs from which bone ([`CookedSway`]), and its parts
//! carry the shapes that move it. Here each sway is one weight on a spring. The weight
//! rests at a point that goes with the bone, the bone's movement leaves it behind, and
//! how far it is left is what the shapes are given.

use ashlar_people::cooked::{CookedBone, CookedSway};
use bevy::prelude::*;

/// What of a person swings, on their root entity. It is there for a person whose body
/// was cooked with sways, and the people's animation swings them while the person is
/// drawn near.
#[derive(Component, Clone, Debug)]
pub struct Sways(pub(crate) Vec<Sway>);

/// One thing that swings.
#[derive(Clone, Debug)]
pub(crate) struct Sway {
    /// Its name, which its shapes' names hold.
    pub(crate) name: String,
    /// The bone it hangs from, by name.
    pub(crate) bone: String,
    /// Where its weight rests, in the bone's own frame.
    pub(crate) rest: Vec3,
    /// How the bone is turned in the character's axes as the character rests: what
    /// takes a direction in the bone's frame to the axes the shapes move along.
    pub(crate) bind: Quat,
    /// How many times a second it swings.
    rate: f32,
    /// How fast the swing dies.
    damping: f32,
    /// The furthest it is moved, in metres.
    reach: f32,
}

impl Sways {
    /// The sways `cooked` of a body whose skeleton is `bones`, `None` for a body with
    /// none.
    #[must_use]
    pub fn of(cooked: &[CookedSway], bones: &[CookedBone]) -> Option<Self> {
        let turned = |mut bone: usize| {
            let mut turn = Quat::IDENTITY;
            // Parents come before children, so this ends.
            loop {
                let held = bones.get(bone)?;
                turn = Quat::from_array(held.rotation) * turn;
                match held.parent {
                    Some(parent) if usize::from(parent) < bone => bone = usize::from(parent),
                    Some(_) => return None,
                    None => return Some(turn.normalize()),
                }
            }
        };
        let sways: Vec<Sway> = cooked
            .iter()
            .filter_map(|sway| {
                Some(Sway {
                    name: sway.name.clone(),
                    bone: bones.get(usize::from(sway.bone))?.name.clone(),
                    rest: Vec3::from_array(sway.rest),
                    bind: turned(usize::from(sway.bone))?,
                    rate: sway.rate,
                    damping: sway.damping,
                    reach: sway.reach,
                })
            })
            .collect();
        (!sways.is_empty()).then_some(Self(sways))
    }

    /// These sways and those of `more` that have another name, `None` for none at all:
    /// what a body swings, and what the things it wears do.
    #[must_use]
    pub fn with(body: Option<&Self>, more: Option<Self>) -> Option<Self> {
        let mut sways = body.map(|sways| sways.0.clone()).unwrap_or_default();
        for sway in more.into_iter().flat_map(|more| more.0) {
            if !sways.iter().any(|held| held.name == sway.name) {
                sways.push(sway);
            }
        }
        (!sways.is_empty()).then_some(Self(sways))
    }

    /// Which of the sways is called `name`.
    pub(crate) fn named(&self, name: &str) -> Option<usize> {
        self.0.iter().position(|sway| sway.name == name)
    }
}

/// The longest step the spring is taken over at once, in seconds. A frame longer than
/// this is taken in several, so a sway swings alike at any frame rate.
const STEP: f32 = 1.0 / 240.0;

/// A frame longer than this, in seconds, is a gap: the person was hidden or the game
/// stood still, and the weight is put back where it rests.
const GAP: f32 = 0.15;

/// A rest point that moves faster than this, in metres a second, was not carried there:
/// the person was put somewhere else, and the weight goes with them. Nobody runs a third
/// as fast.
const PUT: f32 = 30.0;

/// The weight of one sway, from one frame to the next.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Swing {
    /// Where the weight is, in the world.
    at: Vec3,
    /// How fast it moves.
    speed: Vec3,
    /// Where it rested when last seen, `None` before the first frame and after a gap.
    rest: Option<Vec3>,
    /// Whether it has been given the speed of what carries it.
    carried: bool,
}

impl Swing {
    /// Carries the weight through `dt` seconds in which its rest point has moved to
    /// `rest`, and answers how far the weight is left from it, in the world: no further
    /// than the sway reaches, and nearing that softly.
    pub(crate) fn advance(&mut self, rest: Vec3, dt: f32, sway: &Sway) -> Vec3 {
        let Some(was) = self.rest.replace(rest) else {
            *self = Self {
                at: rest,
                rest: Some(rest),
                ..Self::default()
            };
            return Vec3::ZERO;
        };
        if !(dt > 0.0 && dt <= GAP) || was.distance(rest) > PUT * dt {
            *self = Self {
                at: rest,
                rest: Some(rest),
                ..Self::default()
            };
            return Vec3::ZERO;
        }
        let carried = (rest - was) / dt;
        if !self.carried {
            // Until now it has gone with what carries it.
            self.carried = true;
            self.at = was;
            self.speed = carried;
        }
        let pull = std::f32::consts::TAU * sway.rate;
        // The count is small and whole: a frame is under `GAP`.
        let steps = (dt / STEP).ceil().clamp(1.0, 64.0);
        let step = dt / steps;
        let mut taken = 0.0;
        while taken < steps {
            // The weight is pulled to where its rest point stood as the step began, which
            // is where the weight itself stands when it is carried steadily: pulled to
            // where the point will be, it would run a step ahead of whoever walks.
            let goal = was.lerp(rest, taken / steps);
            let force =
                (goal - self.at) * pull * pull + (carried - self.speed) * 2.0 * sway.damping * pull;
            self.speed += force * step;
            self.at += self.speed * step;
            taken += 1.0;
        }
        let left = self.at - rest;
        let far = left.length();
        if far > sway.reach * 4.0 && far > 0.0 {
            // Far past its reach it is drawn in, so a hard knock is over soon.
            self.at = rest + left * (sway.reach * 4.0 / far);
        }
        if far <= 1e-6 || sway.reach <= 0.0 {
            return Vec3::ZERO;
        }
        left * (sway.reach * (far / sway.reach).tanh() / far)
    }

    /// Puts the weight back where it rests, as after a gap.
    pub(crate) fn settle(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hair() -> Sway {
        Sway {
            name: "hair".to_owned(),
            bone: "head".to_owned(),
            rest: Vec3::new(0.0, -0.2, 0.0),
            bind: Quat::IDENTITY,
            rate: 1.6,
            damping: 0.4,
            reach: 0.06,
        }
    }

    /// A head that stands, moves off along `x` at a metre a second for a second, and
    /// stops: how far the weight is left along `x` at each frame, at `hz` frames a second.
    fn start_and_stop(hz: u16) -> Vec<f32> {
        let sway = hair();
        let mut swing = Swing::default();
        let dt = 1.0 / f32::from(hz);
        (0..hz * 4)
            .map(|frame| {
                let time = f32::from(frame) * dt;
                let rest = Vec3::X * (time - 1.0).clamp(0.0, 1.0);
                swing.advance(rest, dt, &sway).x
            })
            .collect()
    }

    #[test]
    fn it_is_left_behind_at_a_start_swings_past_at_a_stop_and_comes_to_rest() {
        let hz = 60;
        let left = start_and_stop(hz);
        let second = usize::from(hz);
        assert!(
            left[..second].iter().all(|left| *left == 0.0),
            "still while the head is"
        );
        let behind = left[second..second * 2].iter().copied().fold(0.0, f32::min);
        assert!((-0.06..-0.02).contains(&behind), "left behind by {behind}");
        // Carried along at a steady speed it hangs where it rests.
        assert!(
            left[second * 2 - 1].abs() < 0.01,
            "{}",
            left[second * 2 - 1]
        );
        let past = left[second * 2..second * 3]
            .iter()
            .copied()
            .fold(0.0, f32::max);
        assert!((0.02..0.06).contains(&past), "swung past by {past}");
        assert!(
            left[second * 4 - 1].abs() < 0.002,
            "at rest: {}",
            left[second * 4 - 1]
        );
        assert!(
            left.iter().all(|left| left.abs() < 0.06),
            "never past its reach"
        );
    }

    #[test]
    fn it_swings_alike_at_any_frame_rate() {
        let slow = start_and_stop(30);
        let fast = start_and_stop(120);
        for frame in 0..slow.len() {
            let (slow, fast) = (slow[frame], fast[frame * 4]);
            assert!(
                (slow - fast).abs() < 0.004,
                "frame {frame}: {slow} and {fast}"
            );
        }
    }

    #[test]
    fn carried_steadily_it_is_neither_left_behind_nor_ahead() {
        let sway = hair();
        // A walk at a metre a second, at frame rates that divide the spring's step and
        // ones that do not, and with frames of uneven length.
        for rate in [30.0_f32, 60.0, 144.0, 147.3, 240.0, 500.0] {
            let mut swing = Swing::default();
            let mut at = 0.0;
            let mut worst: f32 = 0.0;
            for frame in 0..600_u16 {
                let dt = if frame % 3 == 0 {
                    1.3 / rate
                } else {
                    0.85 / rate
                };
                at += dt;
                let left = swing.advance(Vec3::Z * at, dt, &sway);
                worst = worst.max(left.length());
            }
            assert!(worst < 1e-4, "{worst} m off at {rate} frames a second");
        }
    }

    #[test]
    fn a_gap_or_a_person_put_elsewhere_leaves_nothing_swinging() {
        let sway = hair();
        let mut swing = Swing::default();
        assert_eq!(swing.advance(Vec3::ZERO, 1.0 / 60.0, &sway), Vec3::ZERO);
        for frame in 1..=10_u8 {
            swing.advance(Vec3::X * f32::from(frame) * 0.03, 1.0 / 60.0, &sway);
        }
        // Put twenty metres off: the weight goes with them.
        assert_eq!(swing.advance(Vec3::X * 20.0, 1.0 / 60.0, &sway), Vec3::ZERO);
        let after = swing.advance(Vec3::X * 20.0, 1.0 / 60.0, &sway);
        assert!(after.length() < 1e-6, "{after}");
        // Half a second unseen.
        swing.advance(Vec3::X * 20.3, 1.0 / 60.0, &sway);
        assert_eq!(swing.advance(Vec3::X * 20.6, 0.5, &sway), Vec3::ZERO);
        swing.settle();
        assert_eq!(swing.advance(Vec3::ONE, 1.0 / 60.0, &sway), Vec3::ZERO);
    }

    #[test]
    fn a_bodys_sways_know_their_bones_by_name_and_how_they_rest() {
        let bone = |name: &str, parent, rotation: Quat| CookedBone {
            name: name.to_owned(),
            parent,
            translation: [0.0; 3],
            rotation: rotation.to_array(),
            relaxed: [0.0, 0.0, 0.0, 1.0],
            relaxed_offset: [0.0; 3],
            role: None,
            twist: None,
        };
        let quarter = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        let bones = [
            bone("root", None, quarter),
            bone(
                "head",
                Some(0),
                Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            ),
        ];
        let cooked = |bone| CookedSway {
            name: "hair".to_owned(),
            bone,
            rest: [0.1, 0.0, 0.0],
            rate: 1.5,
            damping: 0.4,
            reach: 0.05,
        };
        let sways = Sways::of(&[cooked(1)], &bones).expect("a sway");
        assert_eq!(sways.named("hair"), Some(0));
        assert_eq!(sways.named("hem"), None);
        assert_eq!(sways.0[0].bone, "head");
        let expected = quarter * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        assert!(sways.0[0].bind.dot(expected).abs() > 1.0 - 1e-6);
        assert!(Sways::of(&[], &bones).is_none());
        assert!(
            Sways::of(&[cooked(7)], &bones).is_none(),
            "a bone the body lacks"
        );
    }
}
