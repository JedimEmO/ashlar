//! Eyes that are turned by shapes, and how eyes that look at somebody move.
//!
//! A person made here has a bone in each eye. A face made for `ARKit` has none: each of
//! its eyes is turned by four shapes, in, out, up and down, and the lids about it follow
//! by shapes of the same names on the skin. How far a shape turns its eye at full weight
//! is the model's own business, so it is measured from the shape.

use ashlar_people::cooked::CookedMesh;
use bevy::prelude::*;

/// The shapes that turn an eye: in, out, up and down, the left eye's and the right's.
const LOOKS: [[&str; 4]; 2] = [
    [
        "eyeLookInLeft",
        "eyeLookOutLeft",
        "eyeLookUpLeft",
        "eyeLookDownLeft",
    ],
    [
        "eyeLookInRight",
        "eyeLookOutRight",
        "eyeLookUpRight",
        "eyeLookDownRight",
    ],
];
/// A shape that turns what it moves by less than this moves the lids about an eye and
/// not the eye, radians.
const TURNS: f32 = 0.26;
/// How far an eye turns aside and up or down, radians: as far as one with a bone does.
const ASIDE: f32 = 0.61;
const TIPPED: f32 = 0.44;
/// How long eyes rest on one part of a face before they go to another, seconds, and how
/// long they take to go.
const REST: f32 = 1.3;
const GOING: f32 = 0.06;

/// How far each of a body's eye-look shapes turns its eye at full weight, radians: on the
/// root of a person whose eyes have no bones and are turned by shapes.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct EyeShapes {
    /// `[in, out, up, down]`, the left eye's and then the right's. Nought for a shape the
    /// body does not have.
    pub turns: [[f32; 4]; 2],
}

impl EyeShapes {
    /// Measures the eye-look shapes of `meshes`: each as the mesh it turns furthest has
    /// it. `None` when no shape turns an eye.
    #[must_use]
    pub fn of(meshes: &[CookedMesh]) -> Option<Self> {
        let turns = LOOKS.map(|eye| {
            eye.map(|name| {
                let turn = meshes
                    .iter()
                    .map(|mesh| turn(mesh, name))
                    .fold(0.0, f32::max);
                if turn >= TURNS { turn } else { 0.0 }
            })
        });
        turns
            .iter()
            .flatten()
            .any(|turn| *turn > 0.0)
            .then_some(Self { turns })
    }

    /// The weight of the shape `name` when the eyes are turned `look` from the head, to
    /// the person's left and downward, in radians. `None` for a shape that turns no eye
    /// of this body.
    #[must_use]
    pub fn weight(&self, name: &str, look: Vec2) -> Option<f32> {
        let (side, shape) = LOOKS.iter().enumerate().find_map(|(side, names)| {
            let shape = names.iter().position(|held| *held == name)?;
            Some((side, shape))
        })?;
        let turn = self.turns[side][shape];
        if turn <= 0.0 {
            return None;
        }
        let aside = look.x.clamp(-ASIDE, ASIDE);
        let down = look.y.clamp(-TIPPED, TIPPED);
        // To the person's left the left eye looks out and the right eye looks in.
        let out = if side == 0 { aside } else { -aside };
        let angle = match shape {
            0 => -out,
            1 => out,
            2 => -down,
            _ => down,
        };
        Some((angle / turn).clamp(0.0, 1.0))
    }
}

/// How far the shape `name` turns what it moves of `mesh` at full weight, radians: what
/// moves furthest goes round the middle of all that moves. Nought for a mesh without it.
fn turn(mesh: &CookedMesh, name: &str) -> f32 {
    let Some(morph) = mesh.morphs.iter().find(|morph| morph.name == name) else {
        return 0.0;
    };
    let moved = |delta: &[f32; 3]| Vec3::from_array(*delta).length();
    let furthest = morph.positions.iter().map(moved).fold(0.0, f32::max);
    if furthest < 1e-5 {
        return 0.0;
    }
    let (mut least, mut most) = (Vec3::MAX, Vec3::MIN);
    for (at, delta) in mesh.positions.iter().zip(&morph.positions) {
        if moved(delta) > furthest * 0.05 {
            least = least.min(Vec3::from_array(*at));
            most = most.max(Vec3::from_array(*at));
        }
    }
    let radius = (most - least).max_element() * 0.5;
    2.0 * (furthest / (2.0 * radius).max(1e-6)).min(1.0).asin()
}

/// Where eyes that look at a face rest, off the point they were given, `time` seconds
/// on: at one of its eyes, at the other, or at its mouth, a second or so at each and
/// quickly between. `seed` is the person's own, in `0..1`, so no two keep time.
#[must_use]
pub fn rests(seed: f32, time: f32) -> Vec2 {
    // Three places on a face a stride or two off: each eye, and the mouth below them.
    const PLACES: [Vec2; 3] = [
        Vec2::new(0.02, 0.0),
        Vec2::new(-0.02, 0.0),
        Vec2::new(0.0, 0.045),
    ];
    let place = |beat: f32| {
        let pick = ((beat * 12.9898 + seed * 78.233).sin() * 43_758.547).rem_euclid(1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "one of three, from a share of one"
        )]
        PLACES[((pick * 3.0) as usize).min(2)]
    };
    // The beats are not even: a rest is longer or shorter than the last by a third.
    let warped = time + 0.35 * (time * 0.9 + seed * std::f32::consts::TAU).sin();
    let beats = warped / REST + seed * 16.0;
    let (beat, into) = (beats.floor(), beats.rem_euclid(1.0) * REST);
    let gone = (into / GOING).clamp(0.0, 1.0);
    let gone = gone * gone * (3.0 - 2.0 * gone);
    place(beat - 1.0).lerp(place(beat), gone)
}

#[cfg(test)]
mod tests {
    use ashlar_people::cooked::CookedMorph;

    use super::*;

    /// A ball of `radius` about `middle`, with a shape of `name` that turns it `angle`
    /// about the axis `about`, and one that lifts a patch of it by `lift`.
    fn eye(middle: Vec3, radius: f32, name: &str, about: Vec3, angle: f32) -> CookedMesh {
        let mut positions = Vec::new();
        for ring in 0_u8..=16 {
            for step in 0_u8..32 {
                let (tilt, round) = (
                    f32::from(ring) / 16.0 * std::f32::consts::PI,
                    f32::from(step) / 32.0 * std::f32::consts::TAU,
                );
                let off = Vec3::new(
                    tilt.sin() * round.cos(),
                    tilt.cos(),
                    tilt.sin() * round.sin(),
                );
                positions.push(middle + off * radius);
            }
        }
        let turned = Quat::from_axis_angle(about, angle);
        let deltas = positions
            .iter()
            .map(|at| (middle + turned * (*at - middle) - *at).to_array())
            .collect::<Vec<_>>();
        CookedMesh {
            positions: positions.iter().map(Vec3::to_array).collect(),
            morphs: vec![CookedMorph {
                name: name.into(),
                normals: vec![[0.0; 3]; deltas.len()],
                positions: deltas,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_shape_that_turns_an_eye_is_measured_and_one_that_moves_a_lid_is_not() {
        let middle = Vec3::new(0.03, 1.6, 0.08);
        let out = eye(middle, 0.013, "eyeLookOutLeft", Vec3::Y, 0.75);
        let up = eye(middle, 0.013, "eyeLookUpLeft", Vec3::X, -0.55);
        // The skin about the eye has the shape too, and it moves a lid by a little.
        let mut lid = eye(middle, 0.02, "eyeLookOutLeft", Vec3::Y, 0.1);
        lid.morphs[0].name = "eyeLookOutLeft".into();
        let eyes = EyeShapes::of(&[lid, out, up]).expect("eyes turned by shapes");
        assert!((eyes.turns[0][1] - 0.75).abs() < 0.02, "{:?}", eyes.turns);
        assert!((eyes.turns[0][2] - 0.55).abs() < 0.02, "{:?}", eyes.turns);
        assert_eq!(eyes.turns[0][0], 0.0, "it has no shape to look in by");
        assert_eq!(eyes.turns[1], [0.0; 4], "nor any for the right eye");

        let lids = eye(middle, 0.02, "eyeLookOutLeft", Vec3::Y, 0.1);
        assert_eq!(EyeShapes::of(&[lids]), None, "lids are not eyes");
        assert_eq!(EyeShapes::of(&[]), None);
    }

    #[test]
    fn eyes_turned_to_the_left_look_out_of_the_left_and_into_the_right() {
        let eyes = EyeShapes {
            turns: [[0.7, 0.8, 0.5, 0.75]; 2],
        };
        let weight = |name: &str, look: Vec2| eyes.weight(name, look).expect("an eye's shape");
        let left = Vec2::new(0.4, 0.0);
        assert!((weight("eyeLookOutLeft", left) - 0.5).abs() < 1e-5);
        assert!((weight("eyeLookInRight", left) - 0.4 / 0.7).abs() < 1e-5);
        assert_eq!(weight("eyeLookInLeft", left), 0.0);
        assert_eq!(weight("eyeLookOutRight", left), 0.0);
        let down = Vec2::new(0.0, 0.3);
        assert!((weight("eyeLookDownLeft", down) - 0.4).abs() < 1e-5);
        assert!((weight("eyeLookDownRight", down) - 0.4).abs() < 1e-5);
        assert_eq!(weight("eyeLookUpLeft", down), 0.0);
        assert!((weight("eyeLookUpRight", -down) - 0.6).abs() < 1e-5);
        // An eye turns no further than one with a bone does.
        assert!((weight("eyeLookOutLeft", Vec2::new(3.0, 0.0)) - ASIDE / 0.8).abs() < 1e-5);
        // A shape that is no eye's is somebody else's to weigh, and so is one this body
        // turns no eye by.
        assert_eq!(eyes.weight("eyeBlinkLeft", left), None);
        let lame = EyeShapes {
            turns: [[0.0; 4], [0.7; 4]],
        };
        assert_eq!(lame.weight("eyeLookOutLeft", left), None);
    }

    #[test]
    fn eyes_rest_on_a_face_a_while_and_go_quickly_to_another_part_of_it() {
        let (mut rested, mut going) = (0_u32, 0_u32);
        let mut places = Vec::<Vec2>::new();
        let mut last = rests(0.37, 0.0);
        for step in 1_u16..6000 {
            let at = rests(0.37, f32::from(step) * 0.005);
            assert!(
                at.x.abs() <= 0.021 && at.y >= -1e-6 && at.y <= 0.046,
                "{at}"
            );
            if at.distance(last) < 1e-6 {
                rested += 1;
                if !places.iter().any(|place| place.distance(at) < 1e-4) {
                    places.push(at);
                }
            } else {
                going += 1;
            }
            last = at;
        }
        assert_eq!(places.len(), 3, "each eye and the mouth: {places:?}");
        assert!(rested > going * 8, "{rested} at rest, {going} going");
        assert!(going > 10, "they do move: {going}");
        assert!(
            rests(0.37, 3.0).distance(rests(0.81, 3.0)) > 1e-4
                || rests(0.37, 4.1) != rests(0.81, 4.1)
        );
    }
}
