//! Welted facings with individually bound eyelets and crossed leather cords.
//! Sample the folded shaft in its own grid. A second, smooth cylinder leaves
//! the ties floating off the front of an ankle boot as the foot rolls.
use crate::{PanelMesh, PanelVertex};
use glam::Vec3;
use std::f32::consts::TAU;

pub(super) struct Shaft<'a> {
    pub points: &'a [Vec3],
    pub stride: usize,
    pub bones: [u16; 4],
    pub height: f32,
    pub scale: f32,
    pub cuff: f32,
}

impl Shaft<'_> {
    fn sample(&self, angle: f32, level: f32, lift: f32) -> PanelVertex {
        let n = self.stride - 1;
        let x = (angle / TAU).rem_euclid(1.) * n as f32;
        let y = level.clamp(0., 1.) * 10.;
        let col = (x.floor() as usize).min(n - 1);
        let row = (y.floor() as usize).min(9);
        let at = |r: usize| {
            let i = r * self.stride + col;
            self.points[i].lerp(self.points[i + 1], x - col as f32)
        };
        let point = at(row).lerp(at(row + 1), y - row as f32);
        let weight =
            |i: usize| super::calf_weight(i as f32 * 0.1 * self.cuff * self.height, self.scale);
        let calf = weight(row) + (weight(row + 1) - weight(row)) * (y - row as f32);
        PanelVertex {
            p: point + Vec3::new(angle.sin(), 0., angle.cos()) * (lift * self.scale),
            joints: self.bones,
            weights: [1. - calf, calf, 0., 0.],
        }
    }

    pub(super) fn lace(&self, trim: &mut PanelMesh, mut eyelets: Option<&mut PanelMesh>) {
        let rise = self.height * self.cuff / self.scale;
        let count = (rise / 0.024).round().clamp(2., 7.) as usize;
        let step = 0.79 / count as f32;
        let offset = |t: f32| 0.34 + 0.06 * t;
        for side in [-1., 1.] {
            // Dark strips protect the turned edges against the pull of the laces.
            trim.grid(5, 20, side < 0., |u, t| {
                let angle = side * (offset(t) + 0.26 * (u - 0.5));
                self.sample(angle, t, 0.0012 + 0.0009 * (4. * u * (1. - u)))
            });
            for row in 0..=count {
                let level = 0.11 + row as f32 * step;
                if let Some(eyelets) = eyelets.as_deref_mut() {
                    eyelets.grid(10, 5, false, |u, v| {
                        let (sin, cos) = (TAU * u).sin_cos();
                        let (up, out) = (TAU * v).sin_cos();
                        let radius = 0.0029 + 0.0011 * out;
                        let angle = side * offset(level) + radius * cos / 0.061;
                        self.sample(angle, level + radius * sin / rise, 0.0022 + 0.0011 * up)
                    });
                }
                if row == count {
                    continue;
                }
                let over = (row % 2 == 0) == (side > 0.);
                trim.grid(12, 6, side > 0., |u, v| {
                    let t = level + u * step;
                    let (sin, cos) = (TAU * v).sin_cos();
                    let angle = side * offset(t) * (2. * u - 1.);
                    let radius = 0.00165;
                    let lift = if over { 0.0053 } else { 0.0017 };
                    let height = 0.0021 + lift * (4. * u * (1. - u)) + radius * sin;
                    self.sample(
                        angle + radius * cos * 0.45 / 0.061,
                        t - radius * cos * side / rise,
                        height,
                    )
                });
            }
        }
    }
}
