//! Locate a point on the fitted panel in front of the wearer.
//! A clasp shares the skin weights under its pin. Giving each end the
//! nearest vertex's weights would bend the metal as the shoulder turns.

use crate::PanelVertex;
use ashlar_people::BakedMesh;
use glam::{Vec2, Vec3};

/// The frontmost triangle that spans x,y. No nearest point fallback:
/// an open neckline is a hole, and cannot hold a pin.
pub(super) fn front(meshes: &[BakedMesh], xy: Vec2) -> Option<(PanelVertex, Vec3)> {
    let mut top = f32::NEG_INFINITY;
    let mut result = None;
    for mesh in meshes {
        for tri in mesh.indices.as_chunks::<3>().0 {
            let ids = tri.map(|k| k as usize);
            let [a, b, c] = ids.map(|k| mesh.positions[k]);
            if !xy.cmpge(a.min(b).min(c).truncate()).all()
                || !xy.cmple(a.max(b).max(c).truncate()).all()
            {
                continue;
            }
            let normal = (b - a).cross(c - a);
            if normal.z.abs() < 1e-12 {
                continue;
            }
            let delta = xy - a.truncate();
            let second = delta.perp_dot((c - a).truncate()) / normal.z;
            let third = (b - a).truncate().perp_dot(delta) / normal.z;
            let first = 1. - second - third;
            if first.min(second).min(third) < -1e-5 {
                continue;
            }
            let hit = a * first + b * second + c * third;
            if hit.z <= top {
                continue;
            }
            top = hit.z;
            let mut point = PanelVertex::rigid(hit, 0);
            let mut weights = [(0u16, 0.); 12];
            let mut count = 0;
            for (id, amount) in ids.into_iter().zip([first, second, third]) {
                for (joint, weight) in mesh.joint_indices[id]
                    .into_iter()
                    .zip(mesh.joint_weights[id])
                {
                    if weight <= 0. || amount <= 0. {
                        continue;
                    }
                    if let Some((_, total)) = weights[..count].iter_mut().find(|(i, _)| *i == joint)
                    {
                        *total += amount * weight;
                    } else {
                        weights[count] = (joint, amount * weight);
                        count += 1;
                    }
                }
            }
            weights.sort_by(|a, b| b.1.total_cmp(&a.1));
            let total = weights[..4].iter().map(|it| it.1).sum::<f32>();
            if total > 0. {
                for (i, &(joint, amount)) in weights[..4].iter().enumerate() {
                    point.joints[i] = joint;
                    point.weights[i] = amount / total;
                }
            }
            let smooth = mesh.normals[ids[0]] * first
                + mesh.normals[ids[1]] * second
                + mesh.normals[ids[2]] * third;
            let outward = smooth.normalize_or(normal.normalize_or(Vec3::Z));
            result = Some((point, if outward.z >= 0. { outward } else { -outward }));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Alloy, PanelMesh};

    #[test]
    fn attachment_follows_the_front_layer_and_interpolates_the_bones() {
        let panel = |depth: f32| {
            let mut m = PanelMesh::default();
            m.grid(1, 1, false, |x, y| {
                PanelVertex::rigid(Vec3::new(x, y, depth), if x < 0.5 { 4 } else { 6 })
            });
            m.finish("sample".into(), Alloy::Silver.binding())
        };
        let cloth = [panel(0.3), panel(0.25)];
        let (pin, n) = front(&cloth, Vec2::new(0.75, 0.25)).expect("front panel");
        assert!(pin.p.distance(Vec3::new(0.75, 0.25, 0.3)) < 1e-6);
        assert!(n.distance(Vec3::Z) < 1e-5);
        assert_eq!(pin.joints[..2], [6, 4]);
        assert_eq!(pin.weights, [0.75, 0.25, 0., 0.]);
        assert!(front(&cloth, Vec2::new(1.02, 0.7)).is_none());
    }
}
