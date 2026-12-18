//! An unbroken skirt follows the pelvis below the belt. Its folds can
//! move independently of the legs that pass under them.
use super::{CookedMesh, CookedMorph, Rig, Side, Vec3, compute_smooth_normals, ramp};
use ashlar_people_anim::Drape;

pub(super) fn fit(mesh: &mut CookedMesh, rig: &Rig) {
    let hip = |side| rig.bind(rig.leg(side).upper);
    let centre = (hip(Side::Left) + hip(Side::Right)) * 0.5;
    let length = |s| hip(s).distance(rig.bind(rig.leg(s).lower));
    let scale = f32::midpoint(length(Side::Left), length(Side::Right)) / 0.434;
    let y = mesh.positions.iter().map(|p| p[1]);
    let waist = y.clone().fold(f32::NEG_INFINITY, f32::max);
    let hem = y.fold(f32::INFINITY, f32::min);
    if !(0.55..1.65).contains(&scale) || (waist - hem) / scale < super::LONG {
        return;
    }
    let (Ok(pelvis), Some(spine)) = (
        u16::try_from(rig.pelvis),
        rig.spine.first().and_then(|i| u16::try_from(*i).ok()),
    ) else {
        return;
    };
    for (i, &p) in mesh.positions.iter().enumerate() {
        let drop = (waist - p[1]) / scale;
        if drop < 0.002 {
            continue;
        }
        let follow = 0.35 * (1. - ramp(drop / 0.079));
        mesh.joint_indices[i] = [pelvis, spine, 0, 0];
        mesh.joint_weights[i] = [1. - follow, follow, 0., 0.];
    }
    let bind: Vec<Vec3> = mesh.positions.iter().map(|&p| Vec3::from(p)).collect();
    let rest = compute_smooth_normals(&bind, &mesh.indices);
    for index in 0..Drape::TARGETS {
        let shifts: Vec<_> = bind
            .iter()
            .map(|&p| {
                let weight = ramp((waist - p.y) / (0.065 * scale));
                Drape::basis(index, (p - centre) / scale) * (weight * scale)
            })
            .collect();
        if shifts.iter().all(|v| v.length_squared() < 1e-14) {
            continue;
        }
        // The control is a displacement in metres. Estimate the gradient
        // near rest instead of baking normals at a one-metre deflection.
        let nudged: Vec<_> = bind
            .iter()
            .zip(&shifts)
            .map(|(&p, &d)| p + 0.003 * d)
            .collect();
        let normals = compute_smooth_normals(&nudged, &mesh.indices)
            .into_iter()
            .zip(&rest)
            .map(|(n, &r)| ((n - r) / 0.003).to_array())
            .collect();
        mesh.morphs.push(CookedMorph {
            name: Drape::name(index),
            positions: shifts.into_iter().map(|d| d.to_array()).collect(),
            normals,
        });
    }
}
