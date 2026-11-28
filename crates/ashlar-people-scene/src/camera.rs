//! Where a shot puts the camera, from where the people in it stand.
//!
//! The scene does not own a camera. It works out a [`View`] each moment, and the game, or
//! the Bevy side's opt-in camera, puts its camera there.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};

use crate::{
    EYES,
    plan::turn,
    script::{Frame, Move, Shot, Side, Target},
};

/// Where the camera is and what it looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Where it is.
    pub eye: Vec3,
    /// The point it looks at.
    pub target: Vec3,
    /// Its vertical field of view, radians.
    pub fov: f32,
    /// The shot's number in the script.
    pub shot: usize,
    /// Seconds into the shot.
    pub into: f32,
}

impl View {
    /// `share` of the way from this view to `other`, `0` to `1`: where a shot that blends
    /// in is between the last and itself. The shot and its time are `other`'s.
    #[must_use]
    pub fn lerp(self, other: Self, share: f32) -> Self {
        let s = share.clamp(0.0, 1.0);
        Self {
            eye: self.eye.lerp(other.eye, s),
            target: self.target.lerp(other.target, s),
            fov: self.fov + (other.fov - self.fov) * s,
            shot: other.shot,
            into: other.into,
        }
    }
}

/// How far below a person's eyes a shot of them is centred, metres: the frame sits a
/// little low so the head has room above it.
const CENTRE: f32 = 0.08;

/// The [`View`] `shot` gives with people where `poses` has them, feet and facing by role,
/// `progress` of the way through its move, eased.
pub(crate) fn frame(
    shot: &Shot,
    poses: &BTreeMap<&str, (Vec3, Vec2, f32)>,
    mark_point: &dyn Fn(&str, f32) -> Option<Vec3>,
    aspect: f32,
    progress: f32,
    (index, into): (usize, f32),
) -> Option<View> {
    let fov = shot.fov.clamp(5.0, 120.0).to_radians();
    let eyes = |role: &str| {
        poses
            .get(role)
            .map(|(feet, _, eyes)| *feet + Vec3::Y * *eyes)
    };
    let flat = |v: Vec2| Vec3::new(v.x, 0.0, v.y);
    let (eye, target) = match &shot.frame {
        Frame::Fixed { from, lift, look } => {
            let eye = mark_point(from, *lift)?;
            let target = match look {
                Target::Mark(mark) => mark_point(mark, EYES)?,
                Target::Role(role) => eyes(role)? - Vec3::Y * CENTRE,
                Target::Camera => return None,
            };
            (eye, target)
        }
        Frame::CloseUp { on, side, distance } => {
            let (_, facing, _) = poses.get(on.as_str())?;
            let head = eyes(on)?;
            // Turning anticlockwise in `[x, z]` turns from `+Z` to `-X`, a person's right.
            let towards = Vec2::from_angle(-side.to_radians()).rotate(*facing);
            (
                head + flat(towards) * *distance,
                head - Vec3::Y * CENTRE * 0.5,
            )
        }
        Frame::TwoShot { a, b, side } => {
            let (one, other) = (eyes(a)?, eyes(b)?);
            let across = Vec2::new(other.x - one.x, other.z - one.z);
            let apart = across.length();
            let along = across.normalize_or(Vec2::X);
            // A person faces `+Z` and their left is `+X`: left of the line from `a` to
            // `b` is the line turned a quarter anticlockwise seen from above.
            let left = Vec2::new(along.y, -along.x);
            let out = match side {
                Side::Left => left,
                Side::Right => -left,
            };
            let middle = (one + other) * 0.5 - Vec3::Y * (CENTRE + 0.25);
            let wide = (fov * 0.5).tan() * aspect.max(0.3);
            let distance = ((apart * 0.5 + 1.0) / wide).max(2.2);
            // A little round towards `a`'s side of the middle, so the two do not stand
            // flat to the lens.
            let off = turn(out, -along, 0.12);
            (middle + flat(off) * distance + Vec3::Y * 0.1, middle)
        }
        Frame::OverShoulder { of, onto, side } => {
            let (over, face) = (eyes(of)?, eyes(onto)?);
            let ahead = Vec2::new(face.x - over.x, face.z - over.z).normalize_or(Vec2::Y);
            // Their right is `-X` when they face `+Z`.
            let right = Vec2::new(-ahead.y, ahead.x);
            let aside = match side {
                Side::Right => right,
                Side::Left => -right,
            };
            (
                over - flat(ahead) * 0.95 + flat(aside) * 0.5 + Vec3::Y * 0.06,
                face - Vec3::Y * CENTRE,
            )
        }
    };
    let (eye, target) = match shot.motion {
        Move::Still => (eye, target),
        Move::Push(metres) => {
            let towards = (target - eye).normalize_or(Vec3::Z);
            let most = (target - eye).length() - 0.3;
            (
                eye + towards * (metres * progress).min(most.max(0.0)),
                target,
            )
        }
        Move::Pan(degrees) => {
            let look = target - eye;
            let turned = Vec2::from_angle((degrees * progress).to_radians())
                .rotate(Vec2::new(look.x, look.z));
            (eye, eye + Vec3::new(turned.x, look.y, turned.y))
        }
        Move::Rise(metres) => (eye + Vec3::Y * metres * progress, target),
    };
    Some(View {
        eye,
        target,
        fov,
        shot: index,
        into,
    })
}
