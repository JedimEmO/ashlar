//! Bake the neutral face a slider at a time. A point has the same displacement
//! on either side of a UV split and on each mesh that meets there, so eyelids,
//! brows and lashes stay together. The live expressions keep their full range.
use anyhow::{Result, ensure};
use ashlar_people::FaceFrame;
use ashlar_people::{BodyPack, MorphCategory, MorphTargetDef, SliderDef, SliderRule};
use glam::{Vec3, vec3};

pub(super) fn add_sliders(
    frame: FaceFrame,
    pack: &mut BodyPack,
    body_vertices: usize,
) -> Result<()> {
    ensure!(
        frame.valid(),
        "face_frame expects eye centres and positive drops to nose, mouth and chin in metres"
    );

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
            let p = frame.point(at);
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
    for (name, field) in frame.controls() {
        let key = format!("face.{name}");
        ensure!(
            !pack.sliders.iter().any(|s| s.name == key)
                && !pack.morphs.iter().any(|m| m.name == key),
            "face_frame would replace an existing control named {key}"
        );
        for &(id, _) in &points {
            offsets[id] = field(pack.mesh.positions[id]);
        }
        let morph = MorphTargetDef::from_dense(&key, MorphCategory::Identity, &offsets, 1e-6);
        ensure!(
            !morph.deltas.is_empty(),
            "face_frame has no vertices under {key}"
        );
        pack.morphs.push(morph);
        pack.sliders.push(SliderDef {
            name: key,
            min: -1.,
            max: 1.,
            default: 0.,
            rule: SliderRule::Facial { frame },
        });
    }
    Ok(())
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
        assert!(frame.valid());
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
            assert!(!invalid.valid());
        }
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
        assert!(add_sliders(FRAME, &mut pack, 2).is_err());
        add_sliders(FRAME, &mut pack, 10).expect("enough vertices for every control");
        assert_eq!(pack.morphs.len(), before + FRAME.controls().len());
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
        assert!(add_sliders(FRAME, &mut pack, 10).is_err());
    }
}
