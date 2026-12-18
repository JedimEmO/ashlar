//! A close taper over the ears and longer layers over the crown.
use super::{Cut, PI, TAU, Vec3, fade, noise, vec3};

fn boundary(az: f32) -> f32 {
    let turn = az.sin().atan2(az.cos()).abs();
    1.21 + 0.052 * az.sin() + 0.034 * (5. * az).sin() + 0.48 * fade(0.74, 1.27, turn)
        - 0.244 * fade(1.27, 1.48, turn)
        + 0.84 * fade(1.62, 2.41, turn)
        + 0.12 * fade(2.46, PI, turn)
}

impl Cut {
    fn layer(&self, turn: f32, t: f32, lift: f32) -> Vec3 {
        let front = fade(-0.1, 0.95, turn.cos());
        let bend = turn - 0.58 * (1. - t).powi(2) - 0.46 * front * (PI * t).sin();
        let arc = boundary(turn) * t + 0.004;
        let wave = (11. * turn + (t * 7. + turn * 3.).sin() + self.phase).sin();
        let crest = (0.046 + 0.105 * front) * (0.9 + 0.3 * wave) * (PI * t).sin();
        let dir = vec3(bend.sin() * arc.sin(), arc.cos(), bend.cos() * arc.sin());
        let mut p = dir * (1.022 + crest + lift);
        if p.y < 0. {
            p.y *= 1.29;
        }
        self.centre + self.radii * p
    }

    pub(super) fn crop(&mut self, seed: u32) {
        for panel in 0..12 {
            self.patch(15, 22, (0.005, 0.495), |cut, u, t| {
                let az = (panel as f32 - u) * TAU / 12.;
                let edge = 0.958 + 0.013 * (39. * az).sin() + 0.016 * (17. * az).sin();
                cut.layer(az, t * edge, -0.02 * fade(0.83, 0.98, t))
            });
        }
        // The lower band hugs the skin and breaks up the edge behind
        // the ears and at the nape. Across the forehead it grows longer.
        for i in 0..180u32 {
            let random = |n| noise(seed.wrapping_add(18347 + 49 * i + n));
            let az = (i as f32 + random(0)) * TAU / 180.;
            let front = fade(-0.12, 0.95, az.cos());
            let skew = (random(2) - 0.5) * 0.13;
            let reach = 1.014 + 0.085 * random(1) + 0.064 * front * random(3);
            self.patch(3, 10, (0.505, 0.745), |cut, u, t| {
                let x = 1. - 2. * u;
                let turn = az + 0.067 * x * (1. - 0.6 * t) + skew * t;
                let v = 0.75 + (reach - 0.75) * t;
                let rise = (0.04 + front * 0.057) * (1. - 0.75 * x * x) * (PI * t).sin();
                cut.layer(turn, v, rise)
            });
        }
        // Successive courses overlap so that the tapered ends cast little
        // shadows on the next course. Longer locks sweep over the forehead.
        for (course, count) in [35, 48, 58, 80].into_iter().enumerate() {
            for i in 0..count {
                let random = |n: u32| noise(seed.wrapping_add(4121 * course as u32 + i * 41 + n));
                let az = (i as f32 + random(1) * 0.72) * TAU / count as f32;
                let from = (0.185 * course as f32 - 0.14 * random(2)).max(0.);
                let front = fade(0.32, 0.87, az.cos());
                let reach = (0.45 + 0.177 * course as f32) + random(3) * (0.137 + 0.10 * front);
                let lift = 0.042 + 0.068 * random(4) + 0.056 * front;
                let skew = (random(5) - 0.52) * 0.18;
                let width = (0.76 + 0.8 * random(6)) * TAU / count as f32;
                let thin = i % 4 == 0;
                self.patch(
                    4,
                    13,
                    if thin { (0.755, 0.995) } else { (0.505, 0.745) },
                    |cut, u, t| {
                        let x = 1. - u * 2.;
                        let q = az + width * x * (1. - 0.81 * fade(0.42, 1., t));
                        let turn = q + skew * t + 0.078 * front * fade(0.63, 1., t);
                        let v = from + (reach - from) * t;
                        let h = lift
                            * (1. - 0.7 * x * x)
                            * fade(0., 0.54, t)
                            * (1. - 0.46 * fade(0.63, 1., t));
                        cut.layer(turn, v, h)
                    },
                );
            }
        }
    }
}
