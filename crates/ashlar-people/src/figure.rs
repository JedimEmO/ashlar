//! Regional fitting for packs which predate the authored figure morphs.

use crate::{BodyPack, BodyRegionMask, CharacterSpec, MorphCategory};
use glam::Vec3;

pub(crate) fn target_name(control: &str, value: f32) -> String {
    format!(
        "figure.{control}_{}",
        if value > 0. { "incr" } else { "decr" }
    )
}

pub(crate) fn fit_missing_targets(pack: &BodyPack, spec: &CharacterSpec, positions: &mut [Vec3]) {
    let values = spec.body_sculpt.controls().map(|(name, value)| {
        if !value.is_finite() || value == 0. {
            return 0.;
        }
        let key = target_name(name, value);
        if pack
            .morphs
            .iter()
            .any(|target| target.category == MorphCategory::Identity && target.name == key)
        {
            0.
        } else {
            value.clamp(-1., 1.)
        }
    });
    if values.iter().all(|v| v.abs() < f32::EPSILON) {
        return;
    }
    let [volume, lift, spacing, firmness, waist, seat, thigh] = values;
    let height = spec.phenotype.height_m.clamp(0.5, 3.0);
    let center_z = pack
        .bones
        .iter()
        .find(|b| b.name == "pelvis" || b.name == "hips")
        .map_or(0., |b| b.head.evaluate(positions).z);
    let regions = BodyRegionMask::TORSO.union(BodyRegionMask::UPPER_LEGS);
    let mut active = vec![false; positions.len()];
    for (quad, region) in pack.mesh.quads.iter().zip(&pack.mesh.face_regions) {
        if regions.contains(*region) {
            for &id in quad {
                active[id as usize] = true;
            }
        }
    }
    for (p, visible) in positions.iter_mut().zip(active) {
        if !visible {
            continue;
        }
        let x = p.x / height;
        let y = p.y / height;
        let z = (p.z - center_z) / height;
        let bell = |distance: f32, radius: f32| (1. - (distance / radius).powi(2)).max(0.).powi(2);
        let breast =
            bell(x.abs() - 0.051, 0.065) * bell(y - 0.726, 0.086) * (z / 0.047).clamp(0., 1.);
        let midriff = bell(y - 0.594, 0.094);
        let rear = bell(y - 0.485, 0.082) * (-z / 0.050).clamp(0., 1.);
        let leg = bell(y - 0.387, 0.105);
        let side = (x / 0.018).clamp(-1., 1.);
        let dx = side * breast * (volume * 0.003 + spacing * 0.009)
            + waist * midriff * x * 0.22
            + thigh * leg * (x - side * 0.056) * 0.22;
        let dy = breast * (lift * 0.021 + firmness * 0.010);
        let dz = breast * (volume * 0.028 + firmness * (y - 0.724) * 0.23)
            + waist * midriff * z * 0.20
            - seat * rear * 0.022
            + thigh * leg * z * 0.22;
        *p += Vec3::new(dx, dy, dz) * height;
    }
}
