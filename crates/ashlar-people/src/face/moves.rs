//! Continuous deformations in the same measured space for a resting
//! face and its expression endpoints.
use super::FaceFrame;
use crate::{BodyPack, SliderRule};
use glam::{Vec3, vec3};
use std::collections::BTreeMap;

/// The pack stores the neutral displacements as ordinary sparse targets.
/// Also evaluate the fields at an expression's destination. Two points
/// meeting in a blink stay together even when they started far apart.
pub(crate) struct Motion {
    frame: FaceFrame,
    active: Vec<(&'static str, Field, f32)>,
    rest: Vec<Vec3>,
    worn: Vec<bool>,
}

impl Motion {
    pub(crate) fn of(pack: &BodyPack, weights: &BTreeMap<String, f32>) -> Option<Self> {
        let mut active = Vec::new();
        let mut measured = None;
        for slider in &pack.sliders {
            let SliderRule::Facial { frame } = slider.rule else {
                continue;
            };
            let Some(&weight) = weights.get(&slider.name) else {
                continue;
            };
            if weight.abs() <= 1e-5 {
                continue;
            }
            let name = slider.name.strip_prefix("face.")?;
            let &(feature, field) = FIELDS.iter().find(|(key, _)| *key == name)?;
            measured = Some(frame);
            active.push((feature, field, weight));
        }
        let frame = measured?;
        let mut rest = vec![Vec3::ZERO; pack.mesh.positions.len()];
        for morph in &pack.morphs {
            let Some(short) = morph.name.strip_prefix("face.") else {
                continue;
            };
            let Some(&(_, _, weight)) = active.iter().find(|(n, _, _)| *n == short) else {
                continue;
            };
            for &delta in &morph.deltas {
                if let Some(slot) = rest.get_mut(delta.vertex as usize) {
                    *slot += morph.decode_delta(delta) * weight;
                }
            }
        }
        let mut worn = vec![false; rest.len()];
        for aux in &pack.aux_submeshes {
            if pack.part_of(&aux.name).is_some() {
                for &v in aux.quads.iter().flatten() {
                    if let Some(slot) = worn.get_mut(v as usize) {
                        *slot = true;
                    }
                }
            }
        }
        Some(Self {
            frame,
            active,
            rest,
            worn,
        })
    }

    pub(crate) fn delta(&self, pack: &BodyPack, vertex: u32, by: Vec3) -> Vec3 {
        let i = vertex as usize;
        if self.worn.get(i).copied() != Some(false) {
            return by;
        }
        let at = self.frame.point(pack.mesh.positions[i] + by);
        let warp = self
            .active
            .iter()
            .map(|&(name, field, w)| displacement(name, field, at) * w)
            .sum::<Vec3>();
        by + warp * (self.frame.span / 60.) - self.rest[i]
    }
}

pub(super) fn fields() -> impl ExactSizeIterator<Item = (&'static str, impl Fn(Vec3) -> Vec3 + Copy)>
{
    FIELDS
        .iter()
        .map(|&(name, field)| (name, move |p| displacement(name, field, p)))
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
    // Move the bridge, mouth and chin together. The blend below the jaw
    // keeps the seam at the base of the neck fixed.
    ("midface_length", |p| {
        let height = rise(9., 51., -p.y) * (1. - rise(84., 145., -p.y));
        let front = rise(-47., 8., p.z) * (1. - rise(42., 72., p.x.abs()));
        Vec3::NEG_Y * (6.3 * height * front)
    }),
    ("temple_width", |p| {
        let temple = both(p, vec3(57., -9., -8.), vec3(40., 62., 48.));
        Vec3::X * (side(p) * 3.9 * temple)
    }),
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
    ("eye_size", |p| {
        let radius = p - vec3(30. * p.x.signum(), 0., 0.);
        radius * (0.108 * socket(p))
    }),
    ("eye_height", |p| Vec3::Y * (2.18 * socket(p))),
    ("eye_depth", |p| Vec3::Z * (3. * socket(p))),
    ("eye_tilt", |p| {
        Vec3::Z.cross(p - vec3(30. * p.x.signum(), 0., 0.)) * (0.115 * side(p) * socket(p))
    }),
    ("brow_arch", |p| {
        vec3(0., 4.7, 1.8) * both(p, vec3(35., 18., 18.), vec3(33., 19., 23.))
    }),
    ("brow_tail", |p| {
        let outer = both(p, vec3(46., 18., 11.), vec3(24., 21., 30.));
        vec3(side(p) * 1.3, 4.0, 0.35) * outer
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
    ("nose_tip", |p| {
        // Lift the tip about the foot of the nose without lifting the bridge.
        let tip = spot(p, vec3(0., -38., 43.), vec3(20., 24., 26.));
        vec3(0., (p.z - 24.) * 0.18, -(p.y + 43.) * 0.18) * tip
    }),
    ("nose_wings", |p| {
        vec3(side(p) * 2.4, -0.82, 0.59) * both(p, vec3(14., -45., 28.), vec3(13., 14., 21.))
    }),
    ("mouth_height", |p| {
        Vec3::Y * (3.05 * spot(p, vec3(0., -68., 23.), vec3(49., 32., 36.)))
    }),
    ("mouth_corners", |p| {
        vec3(0.42 * side(p), 2.65, -0.55) * both(p, vec3(21., -70., 22.), vec3(21., 19., 23.))
    }),
    ("upper_lip", |p| {
        let bow = spot(p, vec3(0., -64., 31.), vec3(28., 13., 14.));
        vec3(0., 0.17 * (p.y + 69.), 1.87) * bow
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
    let jowl = both(p, vec3(35., -87., 1.), vec3(32., 34., 56.));
    let orbit = both(p, vec3(32., -15., 12.), vec3(24., 13., 20.));
    let fold = both(p, vec3(23., -58., 19.), vec3(14., 29., 24.));
    let brow = both(p, vec3(40., 18., 11.), vec3(31., 17., 29.));
    let corners = both(p, vec3(21., -70., 21.), vec3(19., 24., 28.));
    let temple = both(p, vec3(58., 11., -10.), vec3(19., 45., 31.));
    let hollow = both(p, vec3(44., -51., 1.), vec3(35., 33., 37.));
    let neckline = spot(p, vec3(0., -112., -11.), vec3(55., 31., 40.));
    vec3(-1.7 * s, -5.3, -4.) * cheek(p)
        + vec3(-2.6 * s, -1.1, -2.1) * hollow
        + vec3(-3.2 * s, 0., -1.5) * temple
        + vec3(4.1 * s, -8., 3.) * jowl
        + vec3(0., -2.6, 3.8) * orbit
        + vec3(0., -2., -2.65) * fold
        + vec3(0., -4.75, 0.) * brow
        + vec3(0., -2.45, -1.3) * corners
        + vec3(0., -0.28 * (p.y + 69.), -2.1) * lips(p)
        + vec3(0., -6., 5.3) * neckline
        + vec3(0., -4.45, 1.6) * spot(p, vec3(0., -40., 39.), vec3(20., 32., 28.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meeting_point_stays_shared_by_both_lids() {
        use crate::{MorphCategory, MorphTargetDef, SliderDef};
        let frame = FaceFrame {
            eyes: [0., 1.6, 0.1],
            span: 0.06,
            nose: 0.036,
            mouth: 0.069,
            chin: 0.115,
        };
        let mut pack = crate::build_synthetic_pack();
        let centre = Vec3::from(frame.eyes) + vec3(0.029, 0., 0.012);
        let target = centre - Vec3::Y * 0.001;
        pack.mesh.positions[0] = centre + Vec3::Y * 0.004;
        pack.mesh.positions[1] = centre - Vec3::Y * 0.004;
        let mut weights = BTreeMap::new();
        assert!(Motion::of(&pack, &weights).is_none());
        for (name, field) in frame
            .controls()
            .filter(|(name, _)| name.starts_with("eye_"))
        {
            let key = format!("face.{name}");
            let deltas = pack
                .mesh
                .positions
                .iter()
                .copied()
                .map(field)
                .collect::<Vec<_>>();
            pack.morphs.push(MorphTargetDef::from_dense(
                &key,
                MorphCategory::Identity,
                &deltas,
                1e-6,
            ));
            pack.sliders.push(SliderDef {
                name: key.clone(),
                min: -1.,
                max: 1.,
                default: 0.,
                rule: SliderRule::Facial { frame },
            });
            weights.insert(key, 0.88);
        }
        let motion = Motion::of(&pack, &weights).expect("active eyes");
        let mut naive = Vec::new();
        let mut closed = Vec::new();
        for id in [0_u32, 1] {
            let i = id as usize;
            let neutral = pack.mesh.positions[i];
            let rest = neutral + motion.rest[i];
            let delta = target - neutral;
            naive.push(rest + delta);
            let carried = motion.delta(&pack, id, delta);
            let relaxed = rest + carried * 0.18;
            closed.push(relaxed + carried * 0.82);
        }
        assert!(naive[0].distance(naive[1]) > 0.0004);
        assert!(closed[0].distance(closed[1]) < 1e-6);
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
            if !name.starts_with("eye_") {
                for direction in [Vec3::X, Vec3::Y, Vec3::Z, -Vec3::X, -Vec3::Y, -Vec3::Z] {
                    let surface = vec3(30., 0., 0.) + direction * 13.;
                    assert_eq!(displacement(name, field, surface), Vec3::ZERO, "{name}");
                }
            }
        }
        let socket_edge = vec3(30., 0., 13.);
        assert_eq!(socket(socket_edge), 1.);
        assert_eq!(displacement("maturity", maturity, socket_edge), Vec3::ZERO);
    }
}
