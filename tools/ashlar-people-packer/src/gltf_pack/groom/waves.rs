//! A shallow side part, swept around the ears with loose ends down the back.
use super::{Cut, PI, TAU, Vec3, fade, noise, vec3};

impl Cut {
    fn cascade(&self, side: f32, q: f32, t: f32, lift: f32) -> Vec3 {
        let arc = (1.83 * t).min(1.);
        let coil = q * 14. + self.phase + side * 0.8;
        let back = fade(0.84, 1., q);
        let turn = TAU * (2.64 * t + 0.31 * q) + 0.42 * coil.cos();
        let sweep = fade(0.205, 0.49, t);
        let scalp = self.wave(side, q, arc, lift * 0.41);
        let wrap = 1.35 + 0.56 * fade(0.24, 0.5, t) + 0.23 * fade(0.47, 0.59, t);
        let angle = wrap + (PI - wrap) * q;
        let end = fade(0.69, 1.04, t);
        let curl = (turn * 1.24).cos() * 0.085 + 0.048 * coil.sin();
        let thickness = 1.076 + 0.071 * (1. - end) + curl + lift;
        let x = angle.sin() * thickness * (1.12 - 0.062 * end)
            + 0.115 * (turn + 0.63 + 0.36 * coil.sin()).sin() * (1. - back) * fade(0.44, 0.87, t);
        let depth = angle.cos() * thickness - (0.79 - 0.45 * q) * fade(0.32, 0.65, t) - 0.155 * end;
        let reach = 3.32 + 0.95 * q + 0.18 * coil.cos() + 0.092 * (q * 47.).sin();
        let y = (0.298 - t) * reach;
        let x = x + 0.094 * (1. - back) * fade(0.26, 0.40, t) * (1. - fade(0.4, 0.57, t));
        let fall = self.centre + self.radii * vec3(side * x, y, depth);
        scalp.lerp(fall, sweep)
    }

    pub(super) fn waves(&mut self, seed: u32) {
        self.parting(seed);
        for side in [-1., 1.] {
            let along = |u: f32| if side > 0. { 1. - u } else { u };
            for panel in 0..6 {
                self.patch(14, 36, (0.005, 0.495), |cut, u, t| {
                    let q = (panel as f32 + along(u)) / 6.;
                    cut.cascade(side, q, t * 0.91, 0.)
                });
            }
            self.patch(6, 36, (0.005, 0.26), |cut, u, t| {
                let x = along(u);
                let mut edge =
                    cut.cascade(side, 0.11 * (1. - x).powi(2), t * 0.91, -0.22 * (1. - x));
                // Roll the underside into the nape, above the shoulders.
                let loose = (1. - x) * fade(0.32, 0.50, t) * (1. - fade(0.56, 0.755, t));
                edge.x += side * cut.radii.x * 0.23 * loose;
                edge.z += cut.radii.z * loose * 0.39;
                edge.y -= cut.radii.y * loose * 0.17;
                edge
            });
            // Individual waves finish at different heights and turn away from
            // one another. A thin layer follows the same curves a little longer.
            for i in 0..64u32 {
                let random =
                    |k| noise(seed.wrapping_add(i * 43 + k + if side > 0. { 0 } else { 747 }));
                let q = (i as f32 + random(0) * 0.9) / 64.;
                let width = 0.024 + 0.022 * random(1);
                let reach = 0.927 + 0.179 * random(2);
                let height = 0.038 + 0.11 * random(3);
                let slip = (random(4) - 0.5) * 0.15;
                self.patch(
                    4,
                    35,
                    if i % 4 == 0 {
                        (0.755, 0.995)
                    } else {
                        (0.505, 0.745)
                    },
                    |cut, u, t| {
                        let x = along(u) * 2. - 1.;
                        let across = q
                            + x * width * (1. - 0.92 * fade(0.60, 1., t))
                            + slip * fade(0.55, 1., t);
                        let lift = height * (1. - 0.7 * x * x) * (0.82 + 0.18 * (TAU * t).sin());
                        cut.cascade(side, across, t * reach, lift)
                    },
                );
            }
            // Fine bent strands comb outwards over the part and into the
            // locks behind the ear. Avoid a ruler-straight front edge.
            for i in 0..21u32 {
                let random = |n| noise(seed.wrapping_add(9242 + 137 * i + n));
                let sag = 0.048 + 0.114 * random(0);
                let length = 0.22 + random(1) * 0.194;
                self.patch(3, 18, (0.505, 0.745), |cut, u, t| {
                    let x = along(u) * 2. - 1.;
                    let q = 0.022 * x - 0.043 * random(2) * fade(0., 0.54, t);
                    let mut p = cut.cascade(side, q, t * length, 0.032 + 0.038 * random(3));
                    let bend = (PI * t).sin();
                    p.y -= cut.radii.y * sag * bend * (1. - x * 0.26);
                    p.z += cut.radii.z * 0.029 * bend;
                    p
                });
            }
            // Leave a lock loose in front of each ear.
            for i in 0..19u32 {
                let r = noise(seed.wrapping_add(141 + i));
                let length = 0.73 + 0.36 * r + side * 0.042;
                let offset = 0.063 * (r - 0.65);
                self.patch(4, 25, (0.505, 0.745), |cut, u, t| {
                    let x = along(u) * 2. - 1.;
                    let q = offset + 0.039 * x * (1. - t);
                    let mut p = cut.wave(side, q, t * length, 0.043 * (1. - x * x));
                    p.x += side * cut.radii.x * 0.09 * (t * PI * 3.).sin() * fade(0.54, 1., t);
                    p
                });
            }
        }
    }
}
