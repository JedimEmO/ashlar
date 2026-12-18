//! Belt hardware. The frame stays rigid, while the free end and keeper
//! follow the fitted strap around the hip. Dimensions here are millimetres.
use std::f32::consts::{PI, TAU};

use crate::{PanelMesh, PanelVertex};
use ashlar_people::{BakedMesh, MaterialBinding};
use glam::{Vec2, Vec3};

pub(super) struct Belt {
    pub joints: [u16; 4],
    pub weights: [f32; 4],
    pub scale: f32,
    pub path: Vec<Vec3>,
}

impl Belt {
    fn vertex(&self, p: Vec3) -> PanelVertex {
        PanelVertex {
            p,
            joints: self.joints,
            weights: self.weights,
        }
    }

    fn rigid(&self, x: f32, y: f32, z: f32) -> PanelVertex {
        self.vertex(self.path[self.path.len() / 2] + Vec3::new(x, y, z) * self.scale)
    }

    /// Walk from the centre of the buckle along the outside of the strap.
    fn bent(&self, x: f32, y: f32, z: f32) -> PanelVertex {
        let step = if x < 0. { -1 } else { 1 };
        let mut index = self.path.len() / 2;
        let mut remaining = x.abs() * self.scale;
        loop {
            let next = index.wrapping_add_signed(step);
            let start = self.path[index];
            let end = self.path[next];
            let run = start.distance(end);
            if remaining <= run || next == 0 || next == self.path.len() - 1 {
                let axis = |i: usize| {
                    let before = self.path[i.saturating_sub(1)];
                    let after = self.path[(i + 1).min(self.path.len() - 1)];
                    (after - before).normalize_or(Vec3::X)
                };
                let along = (remaining / run.max(1e-6)).min(1.);
                let forward = axis(index).lerp(axis(next), along).normalize_or(Vec3::X);
                let center = start.lerp(end, along);
                let out = forward.cross(Vec3::Y);
                return self.vertex(center + (Vec3::Y * y + out * z) * self.scale);
            }
            remaining -= run;
            index = next;
        }
    }

    pub(super) fn cut(&self, strap: &mut PanelMesh) {
        // The working end folds over the belt. Both edges turn inwards
        // and round off to a narrow tip beside the hip.
        strap.patch(24, 8, false, |u, v| {
            let section = [
                (-1., -0.7),
                (-1., 2.8),
                (-0.97, 3.8),
                (-0.9, 4.),
                (0., 4.2),
                (0.9, 4.),
                (0.97, 3.8),
                (1., 2.8),
                (1., -0.7),
            ];
            let (side, height) = section[(8. * v).round() as usize];
            let x = -136. + u * 150.;
            let round = (1. - u * 7.).max(0.);
            let y = side * (20. - round * round * 17.);
            let press = ((x + 60.).abs() / 12.).min(1.);
            let z = height + 0.8 * press - 5.0 * ((u - 0.80) / 0.20).max(0.).powi(2);
            (self.bent(x, y, z), Vec2::new(u, v))
        });
        // A loop embracing the free end, rolled over the two edges.
        strap.patch(6, 12, false, |u, v| {
            let width = (2. * u - 1.) * 7.;
            let angle = (v - 0.5) * PI;
            let y = 24. * angle.sin();
            let z = 7.8 - 10. * angle.sin().powi(8) - 1.7 * (width / 7.).powi(6);
            (
                self.bent(-60. + width, y, z),
                Vec2::new(v * 0.37, 0.06 + 0.88 * u),
            )
        });
    }

    pub(super) fn forge(&self, material: MaterialBinding, leather: bool) -> BakedMesh {
        let mut iron = PanelMesh::default();
        // A rounded D with a flat hinge post. Two narrow ridges catch
        // light along the bevels, with a shallow chase between them.
        let frame = |u: f32| {
            let (s, c) = (TAU * u.rem_euclid(1.)).sin_cos();
            let power = if leather { 0.55 } else { 0.34 };
            let dx = c.signum() * c.abs().powf(power);
            let dy = s.signum() * s.abs().powf(power);
            Vec2::new(30. * dx - 4.5 * dy * dy * c.max(0.), 27. * dy)
        };
        iron.grid(48, 10, true, |u, v| {
            let rim = frame(u);
            let along = (frame(u + 0.003) - frame(u - 0.003)).normalize_or_zero();
            let profile = [
                (-4.2, 0.),
                (-4.2, 5.7),
                (-3.3, 7.0),
                (-2.25, 7.15),
                (-1.75, 6.4),
                (1.75, 6.4),
                (2.25, 7.15),
                (3.3, 7.0),
                (4.2, 5.7),
                (4.2, 0.),
                (-4.2, 0.),
            ];
            let (radial, height) = profile[(10. * v).round() as usize];
            let q = rim + Vec2::new(along.y, -along.x) * radial;
            self.rigid(q.x, q.y, height)
        });
        // The pin pivots on the left. A slight bend brings its tip over
        // the opposite edge. Two raised ferrules keep it on the pivot.
        iron.grid(20, 8, true, |u, v| {
            let (s, c) = (TAU * v).sin_cos();
            let radius = 2.6 - 2.52 * u.powi(11);
            let arch = 4.6 + 5.7 * (PI * u * 0.61).sin();
            self.rigid(-31. + 66. * u, radius * c, arch + radius * s)
        });
        for side in [-1., 1.] {
            iron.grid(6, 12, false, |u, v| {
                let (s, c) = (TAU * v).sin_cos();
                let r = 5.3 - 0.9 * (2. * u - 1.).powi(4);
                self.rigid(-30. + r * c, side * 8. + (u - 0.5) * 7., 3.3 + r * s)
            });
        }
        if leather {
            // Domed rivets securing the fold on the hinge side, and a
            // rolled eyelet around each adjustment hole toward the tip.
            for x in [47., 66.] {
                for y in [-10., 10.] {
                    iron.grid(10, 4, false, |u, v| {
                        let (s, c) = (TAU * u).sin_cos();
                        let r = 3.6 * (1. - 0.99 * v);
                        self.bent(x + c * r, y + s * r, 2.2 - 2.5 * (1. - v).powi(2))
                    });
                }
            }
            for x in [-84., -105., -126.] {
                iron.grid(12, 5, false, |u, v| {
                    let (s, c) = (TAU * u).sin_cos();
                    let radius = 2.8 + 1.2 * (TAU * v).cos();
                    self.bent(x + radius * c, radius * s, 4.9 + 1.1 * (TAU * v).sin())
                });
            }
        }
        iron.finish_sewn("belt_buckle".into(), material)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_free_end_follows_the_strap_around_a_narrow_waist() {
        let belt = Belt {
            joints: [9, 10, 0, 0],
            weights: [0.6, 0.4, 0., 0.],
            scale: 0.001,
            path: (0..=36)
                .map(|i| {
                    let (s, c) = (PI + TAU * i as f32 / 36.).sin_cos();
                    Vec3::new(s, 0., c) * 0.112
                })
                .collect(),
        };
        let mut strap = PanelMesh::default();
        belt.cut(&mut strap);
        assert!(strap.points.iter().all(|pt| {
            let radius = pt.p.with_y(0.).length();
            (0.106..0.122).contains(&radius)
                && pt.joints == belt.joints
                && pt
                    .weights
                    .iter()
                    .zip(belt.weights)
                    .all(|(a, b)| (a - b).abs() < f32::EPSILON)
        }));
        let front = belt.bent(0., 0., 4.).p;
        let tip = belt.bent(-136., 0., 4.).p;
        assert!(tip.x < -0.09 && tip.z < front.z - 0.06);
    }
}
