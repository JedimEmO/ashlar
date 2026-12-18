//! Bake the neutral face a slider at a time. A point has the same displacement
//! on either side of a UV split and on each mesh that meets there, so eyelids,
//! brows and lashes stay together. The live expressions keep their full range.
use anyhow::{Result, ensure};
use ashlar_people::{BodyPack, MorphCategory, MorphTargetDef, SliderDef, SliderRule};
use glam::{Vec3, vec3};
use serde::{Deserialize, Serialize};

/// Measurements of an upright face looking along +Z, in metres in the pack's bind.
/// Measure the eyes at the centres of the eyeballs. Measure the other heights
/// vertically down from the line through those centres.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceFrame {
    /// Midpoint of the eyes.
    pub eyes: [f32; 3],
    /// Separation of the eyes.
    pub span: f32,
    /// Drop to the tip of the nose.
    pub nose: f32,
    /// Drop to the line where the lips meet.
    pub mouth: f32,
    /// Drop to the underside of the chin.
    pub chin: f32,
}

// Millimetres on a face with a 60 mm eye separation. The drops distinguish
// a tall midface from a long chin. Map each interval separately and put a
// displacement back into the character's scale only once.
impl FaceFrame {
    fn validate(self) -> Result<()> {
        ensure!(
            Vec3::from(self.eyes).is_finite()
                && (0.02..=0.2).contains(&self.span)
                && (0.2..=1.2).contains(&(self.nose / self.span))
                && (0.15..=1.).contains(&((self.mouth - self.nose) / self.span))
                && (0.25..=1.5).contains(&((self.chin - self.mouth) / self.span)),
            "face_frame expects eye centres and positive drops to nose, mouth and chin in metres"
        );
        Ok(())
    }

    fn point(self, at: Vec3) -> Vec3 {
        let relative = at - Vec3::from(self.eyes);
        let d = -relative.y;
        let drop = if d < 0. {
            d * 60. / self.span
        } else if d < self.nose {
            d * 36. / self.nose
        } else if d < self.mouth {
            36. + (d - self.nose) * 33. / (self.mouth - self.nose)
        } else {
            69. + (d - self.mouth) * 46. / (self.chin - self.mouth)
        };
        vec3(
            relative.x * 60. / self.span,
            -drop,
            relative.z * 60. / self.span,
        )
    }

    pub(super) fn add_sliders(self, pack: &mut BodyPack, body_vertices: usize) -> Result<()> {
        self.validate()?;
        // A strand crossing a cheek and a necklace below the chin belong to
        // the wardrobe. Include attached features such as lashes and brows,
        // but leave removable pieces in their own fit.
        let mut attached = vec![false; pack.mesh.positions.len()];
        attached[..body_vertices].fill(true);
        for mesh in &pack.aux_submeshes {
            if pack.part_of(&mesh.name).is_none() {
                for &i in mesh.quads.iter().flatten() {
                    attached[i as usize] = true;
                }
            }
        }
        let points: Vec<_> = pack
            .mesh
            .positions
            .iter()
            .enumerate()
            .filter(|(id, _)| attached[*id])
            .filter_map(|(id, &at)| {
                let p = self.point(at);
                (p.x.abs() < 105. && (-154.0..78.).contains(&p.y) && (-103.0..95.).contains(&p.z))
                    .then_some((id, p))
            })
            .collect();
        for (label, centre, radius) in [
            ("eye", vec3(30., 0., 12.), 15.),
            ("other eye", vec3(-30., 0., 12.), 15.),
            ("lips", vec3(0., -69., 30.), 18.),
            ("chin", vec3(0., -108., 18.), 18.),
        ] {
            ensure!(
                points
                    .iter()
                    .any(|&(id, p)| id < body_vertices && p.distance(centre) < radius),
                "face_frame cannot find skin near {label} on the primary mesh. Check the neutral bind, units and facing"
            );
        }

        let mut offsets = vec![Vec3::ZERO; pack.mesh.positions.len()];
        for &(name, field) in FIELDS {
            let key = format!("face.{name}");
            ensure!(
                !pack.sliders.iter().any(|s| s.name == key)
                    && !pack.morphs.iter().any(|m| m.name == key),
                "face_frame would replace an existing control named {key}"
            );
            for &(id, p) in &points {
                offsets[id] = displacement(name, field, p) * (self.span / 60.);
            }
            let morph = MorphTargetDef::from_dense(&key, MorphCategory::Identity, &offsets, 1e-6);
            ensure!(
                !morph.deltas.is_empty(),
                "face_frame has no vertices under {key}"
            );
            pack.morphs.push(morph);
            pack.sliders.push(SliderDef {
                name: key.clone(),
                min: -1.,
                max: 1.,
                default: 0.,
                rule: SliderRule::Direct {
                    target: key,
                    bias: 0.,
                },
            });
        }
        Ok(())
    }
}

// Compact support. Past the radius no vertex has to travel in the pack.
fn rise(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn spot(p: Vec3, c: Vec3, r: Vec3) -> f32 {
    let q = ((p - c) / r).length_squared();
    (1. - q).max(0.).powi(3)
}
fn side(p: Vec3) -> f32 {
    (p.x / 12.).clamp(-1., 1.)
}
fn both(p: Vec3, c: Vec3, r: Vec3) -> f32 {
    spot(p.with_x(p.x.abs()), c, r)
}
fn socket(p: Vec3) -> f32 {
    let d = p.with_x(p.x.abs()).distance(vec3(30., 0., 0.));
    1. - rise(15., 31., d)
}
fn cheek(p: Vec3) -> f32 {
    both(p, vec3(43., -31., 5.), vec3(44., 41., 55.)) * (1. - socket(p))
}
fn mandible(p: Vec3) -> f32 {
    // The angle of the jaw carries the whole lower cheek. Pulling only
    // the point at the hinge leaves a hollow above it on a broad face.
    rise(21., 82., -p.y)
        * (1. - rise(93., 144., -p.y))
        * rise(-97., -37., p.z)
        * (1. - rise(1., 42., p.z))
        * (1. - rise(57., 81., p.x.abs()))
}
fn chin(p: Vec3) -> f32 {
    spot(p, vec3(0., -105., 19.), vec3(64., 39., 68.))
}
fn lips(p: Vec3) -> f32 {
    spot(p, vec3(0., -69., 31.), vec3(37., 17., 19.))
}

type Field = fn(Vec3) -> Vec3;

// Each eye moves as a whole. The surrounding lids and socket follow it.
// No other control should change the surface of the eyeball.
fn displacement(name: &str, field: Field, p: Vec3) -> Vec3 {
    let shift = field(p);
    if name.starts_with("eye_") {
        return shift;
    }
    let radius = p.with_x(p.x.abs()).distance(vec3(30., 0., 0.));
    shift * rise(14., 22., radius)
}

const FIELDS: &[(&str, Field)] = &[
    ("jaw_width", |p| Vec3::X * ((p.x / 49.) * 7.8 * mandible(p))),
    ("jaw_angle", |p| {
        vec3(side(p) * 1.2, -6., -1.5) * mandible(p) * rise(6., 43., p.x.abs())
    }),
    ("chin_length", |p| vec3(0., -6., 1.) * chin(p)),
    ("chin_depth", |p| Vec3::Z * (7. * chin(p))),
    ("chin_width", |p| Vec3::X * (p.x * 0.25 * chin(p))),
    ("cheekbone", |p| vec3(side(p) * 4.5, 2., 4.) * cheek(p)),
    ("cheek_fullness", |p| {
        vec3(side(p) * 4.5, 0., 3.3) * both(p, vec3(43., -54., -4.), vec3(43., 58., 61.))
    }),
    ("eye_spacing", |p| Vec3::X * (side(p) * 2.65 * socket(p))),
    ("eye_depth", |p| Vec3::Z * (3. * socket(p))),
    ("eye_tilt", |p| {
        Vec3::Z.cross(p - vec3(30. * p.x.signum(), 0., 0.)) * (0.115 * side(p) * socket(p))
    }),
    ("brow_arch", |p| {
        vec3(0., 4.7, 1.8) * both(p, vec3(35., 18., 18.), vec3(33., 19., 23.))
    }),
    ("brow_ridge", |p| {
        vec3(0., -1., 4.5) * both(p, vec3(22., 21., 18.), vec3(37., 23., 25.)) * (1. - socket(p))
    }),
    ("nose_bridge", |p| {
        Vec3::Z * (6. * spot(p, vec3(0., -8., 27.), vec3(19., 37., 28.)))
    }),
    ("nose_length", |p| {
        vec3(0., -4.7, 1.) * spot(p, vec3(0., -37., 41.), vec3(25., 31., 32.))
    }),
    ("nose_depth", |p| {
        Vec3::Z * (4.8 * spot(p, vec3(0., -33., 41.), vec3(23., 38., 36.)))
    }),
    ("nose_width", |p| {
        Vec3::X * (p.x * 0.29 * spot(p, vec3(0., -41., 30.), vec3(29., 26., 30.)))
    }),
    ("mouth_width", |p| {
        Vec3::X * (p.x * 0.27 * spot(p, vec3(0., -69., 27.), vec3(52., 24., 31.)))
    }),
    ("lip_fullness", |p| {
        vec3(0., 0.33 * (p.y + 69.), 2.7) * lips(p)
    }),
    ("asymmetry", |p| {
        vec3(1.8, side(p) * 1.25, 0.) * spot(p, vec3(0., -74., 20.), vec3(68., 76., 64.))
    }),
    ("maturity", maturity),
];

fn maturity(p: Vec3) -> Vec3 {
    let s = side(p);
    let jowl = both(p, vec3(37., -85., 5.), vec3(27., 32., 52.));
    let orbit = both(p, vec3(32., -15., 12.), vec3(23., 12., 20.)) * (1. - socket(p));
    let fold = both(p, vec3(24., -57., 19.), vec3(13., 25., 19.));
    let brow = both(p, vec3(40., 17., 11.), vec3(28., 15., 29.));
    vec3(-2. * s, -4., -5.) * cheek(p)
        + vec3(4. * s, -6., 2.) * jowl
        + vec3(0., -1.4, 2.6) * orbit
        + vec3(0., -2., -2.2) * fold
        + vec3(0., -3., 0.) * brow
        + vec3(0., -0.19 * (p.y + 69.), -1.5) * lips(p)
        + vec3(0., -3., 1.5) * spot(p, vec3(0., -40., 39.), vec3(19., 28., 27.))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: FaceFrame = FaceFrame {
        eyes: [0., 1.6, 0.1],
        span: 0.06,
        nose: 0.036,
        mouth: 0.069,
        chin: 0.115,
    };

    #[test]
    fn scale_and_proportion_are_measured_at_the_landmarks() {
        let frame = FaceFrame {
            span: 0.08,
            nose: 0.06,
            mouth: 0.09,
            chin: 0.15,
            ..FRAME
        };
        frame.validate().expect("plausible landmarks");
        for (drop, desired) in [(0., 0.), (0.06, 36.), (0.09, 69.), (0.15, 115.)] {
            let at = Vec3::from(frame.eyes) + vec3(0.04, -drop, 0.);
            assert!(frame.point(at).distance(vec3(30., -desired, 0.)) < 0.001);
        }
        for invalid in [
            FaceFrame {
                span: f32::NAN,
                ..FRAME
            },
            FaceFrame {
                eyes: [f32::INFINITY; 3],
                ..FRAME
            },
            FaceFrame {
                chin: 0.068,
                ..FRAME
            },
            FaceFrame { nose: 36., ..FRAME },
        ] {
            assert!(invalid.validate().is_err());
        }
    }

    #[test]
    fn mirrored_features_and_a_rigid_eye_socket() {
        let reflect = |p: Vec3| p.with_x(-p.x);
        for &(name, field) in FIELDS {
            if name == "asymmetry" {
                continue;
            }
            for p in [
                vec3(15., -43., 34.),
                vec3(46., -73., 3.),
                vec3(23., -3., 9.),
                vec3(38., 14., 12.),
                vec3(2., -111., 13.),
            ] {
                assert!(
                    reflect(field(p)).distance(field(reflect(p))) < 1e-5,
                    "{name}"
                );
            }
            if !matches!(name, "eye_spacing" | "eye_tilt" | "eye_depth") {
                for direction in [Vec3::X, Vec3::Y, Vec3::Z, -Vec3::X, -Vec3::Y, -Vec3::Z] {
                    let surface = vec3(30., 0., 0.) + direction * 13.;
                    assert_eq!(displacement(name, field, surface), Vec3::ZERO, "{name}");
                }
            }
        }
        let socket_edge = vec3(30., 0., 13.);
        assert_eq!(socket(socket_edge), 1.);
        assert_eq!(maturity(socket_edge), Vec3::ZERO);
    }

    #[test]
    fn neutral_sliders_move_coincident_surfaces_together_and_leave_the_neck() {
        let mut pack = ashlar_people::build_synthetic_pack();
        let before = pack.morphs.len();
        let at = |p| Vec3::from(FRAME.eyes) + p * 0.001;
        pack.mesh.positions = [
            vec3(30., 0., 12.),
            vec3(-30., 0., 12.),
            vec3(0., -69., 29.),
            vec3(0., -108., 18.),
            vec3(21., -96., 16.),
            vec3(10., -36., 39.),
            vec3(35., 19., 16.),
            vec3(42., -43., 2.),
            vec3(37., -3., 11.),
            vec3(0., -180., -43.),
            vec3(35., 19., 16.),
            vec3(2., -8., 26.),
            vec3(13., -68., 28.),
            vec3(35., 19., 16.),
        ]
        .map(at)
        .into();
        pack.aux_submeshes = vec![
            ashlar_people::AuxSubmeshTemplate::simple("brows", "skin", vec![[10, 11, 12, 10]]),
            ashlar_people::AuxSubmeshTemplate::simple("fringe", "hair", vec![[13; 4]]),
        ];
        pack.parts = vec![
            ron::from_str(r#"(name:"cut", slot:"hair", meshes:["fringe"])"#).expect("hair part"),
        ];
        assert!(FRAME.add_sliders(&mut pack, 2).is_err());
        FRAME
            .add_sliders(&mut pack, 10)
            .expect("enough vertices for every control");
        assert_eq!(pack.morphs.len(), before + FIELDS.len());
        for morph in &pack.morphs[before..] {
            assert_eq!(morph.category, MorphCategory::Identity);
            let delta = |i| morph.deltas.iter().find(|v| v.vertex == i).map(|v| v.d);
            assert_eq!(delta(9), None);
            assert_eq!(delta(13), None, "leave removable hair alone");
            assert_eq!(delta(6), delta(10));
            if morph.name == "face.brow_arch" {
                assert!(delta(10).is_some());
            }
            assert!(
                pack.sliders
                    .iter()
                    .any(|s| s.name == morph.name && s.default == 0.)
            );
        }
        assert!(FRAME.add_sliders(&mut pack, 10).is_err());
    }
}
