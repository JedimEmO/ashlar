//! The points of a long cut settle on the back. Use the bind skin to
//! transfer motion from both shoulder blades, including asymmetric rolls.
//! The named trunk joint is the fallback on sparse or very narrow bodies.
use super::{Cut, Primitive, fade};
use glam::Vec3;

impl Cut {
    pub(super) fn drape(&mut self, skin: &[Primitive], fallback: u16) {
        let centre = self.centre;
        let scale = self.radii.y / 0.089;
        let to_local = |p: Vec3| (p - centre) / scale;
        let back: Vec<_> = skin
            .iter()
            .flat_map(|p| p.positions.iter().zip(&p.influences))
            .filter_map(|(&p, &w)| {
                let local = to_local(p);
                (local.x.abs() < 0.146 && local.y < -0.119 && local.y > -0.40 && local.z < -0.046)
                    .then_some((local, w))
            })
            .collect();
        let mut joints = Vec::<(u16, f32)>::new();
        for (p, weights) in self.mesh.positions.iter().zip(&mut self.mesh.influences) {
            let local = to_local(*p);
            let amount = fade(0.046, 0.155, -local.y) * fade(0.038, 0.108, -local.z);
            if amount <= 0. {
                continue;
            }
            joints.clear();
            let mut total = 0.;
            for &(point, influences) in &back {
                let delta = (local - point) * Vec3::new(1., 1., 0.26);
                let dist = delta.length_squared() / 0.049_f32.powi(2);
                if dist >= 1. {
                    continue;
                }
                let kernel = (1. - dist).powi(3);
                for (joint, weight) in influences {
                    if weight <= 0. {
                        continue;
                    }
                    let contribution = kernel * weight;
                    total += contribution;
                    if let Some((_, sum)) = joints.iter_mut().find(|(known, _)| *known == joint) {
                        *sum += contribution;
                    } else {
                        joints.push((joint, contribution));
                    }
                }
            }
            if total <= 1e-6 {
                *weights = [
                    (self.bone, 1. - amount),
                    (fallback, amount),
                    (0, 0.),
                    (0, 0.),
                ];
                continue;
            }
            for (_, weight) in &mut joints {
                *weight *= amount / total;
            }
            if let Some((_, head)) = joints.iter_mut().find(|(known, _)| *known == self.bone) {
                *head += 1. - amount;
            } else {
                joints.push((self.bone, 1. - amount));
            }
            joints.sort_by(|a, b| b.1.total_cmp(&a.1));
            let sum: f32 = joints.iter().take(4).map(|j| j.1).sum();
            *weights = std::array::from_fn(|i| {
                joints
                    .get(i)
                    .map_or((0, 0.), |&(joint, w)| (joint, w / sum))
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec3;

    fn surface(joint: u16, points: Vec<Vec3>) -> Primitive {
        Primitive {
            influences: vec![[(joint, 1.), (0, 0.), (0, 0.), (0, 0.)]; points.len()],
            positions: points,
            normals: None,
            uvs: vec![],
            colors: None,
            triangles: vec![],
            morphs: vec![],
            material: 0,
            material_name: String::new(),
        }
    }

    #[test]
    fn a_roll_of_one_shoulder_leaves_the_other_side_free() {
        let neck = vec3(0., 1.599, 0.015);
        let left = vec3(-0.061, 1.39, -0.102);
        let right = vec3(0.061, 1.39, -0.102);
        let tips = vec3(0., 0., -0.043);
        let mut cut = Cut {
            centre: neck,
            radii: vec3(0.077, 0.089, 0.094),
            phase: 0.,
            bone: 1,
            mesh: surface(
                1,
                vec![neck, left + tips, right + tips, vec3(0., 1.31, -0.139)],
            ),
        };
        let skin = [surface(3, vec![left]), surface(4, vec![right])];
        cut.drape(&skin, 2);
        for (weights, expected) in cut.mesh.influences.iter().zip([1, 3, 4, 2]) {
            let follow = weights
                .iter()
                .find(|(joint, _)| *joint == expected)
                .expect("the near bone")
                .1;
            assert!((follow - 1.).abs() < 1e-5);
        }
    }
}
