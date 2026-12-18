//! Two curtains leave a common line of roots. The inner layer closes at the
//! nape and the outer locks can separate, curl under and end at different heights.
use super::{Cut, PI, TAU, Vec3, fade, noise, vec3};

impl Cut {
    /// q runs from the front of each curtain to the centre back.
    /// t measures the length of a strand from the part.
    pub(super) fn wave(&self, side: f32, q: f32, t: f32, lift: f32) -> Vec3 {
        let back = fade(0.78, 1., q);
        let line = 1.124 - q * 1.51;
        let root = vec3(-0.24 * (1. - back), line.cos(), line.sin()).normalize();
        let roll = 0.82 + 0.106 * side;
        let phase = q * 22. + self.phase;
        let crest = (phase + 0.45 * side + (q * 11.).sin() * 0.41).sin();
        let clump = (phase * 2.25 - t * 4. + side).cos();
        let bend = (t * 2.28 * TAU + phase * 0.29 + side).sin();
        let drop = fade(0.42, 0.73, t);
        let turn = (roll + (PI - roll) * q)
            + (1. - back) * (-0.11 * fade(0.65, 1., t) + 0.044 * bend + 0.15 * (t * PI).sin());
        let rim = vec3(side * turn.sin(), 0., turn.cos());
        // Round the turn from scalp to hanging hair. The quadratic gives
        // both curves the same tangent throughout the transition.
        let hanging = if t > 0.768 {
            t - 0.56
        } else {
            (t - 0.352).max(0.).powi(2) / 0.832
        };
        let s = (t - hanging) / 0.56;
        let angle = root.dot(rim).clamp(-1., 1.).acos();
        let ray = (root * ((1. - s) * angle).sin() + rim * (s * angle).sin()).normalize();
        let tip = fade(0.82, 1.08, t);
        let body = 0.113 + 0.035 * crest + 0.017 * clump + lift;
        let depth =
            1.013 + body * fade(0., 0.177, t) + 0.036 * (s * PI).sin() + 0.046 * bend * drop
                - 0.139 * tip;
        let mut p = ray * depth;
        p.z -= 0.057 * (1. - fade(0., 0.24, q)) * fade(0., 0.21, t) * (1. - fade(0.26, 0.51, t));
        p.x *= 1. + 0.084 * drop;

        let end = 1.21 - 0.34 * q + 0.028 * crest + 0.013 * clump;
        p.y -= hanging * end / 0.43;
        p.y += (1. - back) * 0.047 * (PI * s).sin();
        self.centre + self.radii * p
    }

    pub(super) fn bob(&mut self, seed: u32) {
        for side in [-1., 1.] {
            let orient = |u: f32| if side > 0. { 1. - u } else { u };
            for panel in 0..7 {
                self.patch(14, 26, (0.005, 0.495), |cut, u, t| {
                    let q = (panel as f32 + orient(u)) / 7.;
                    cut.wave(side, q, t * 0.919, 0.)
                });
            }
            // Fold the edge under at the forehead and the neck, and feather it
            // with finer, separate wisps. No exposed cut planes in profile.
            self.patch(4, 25, (0.005, 0.13), |cut, u, t| {
                let x = orient(u);
                let q = 0.02 * (1. - x).powi(2);
                cut.wave(side, q, t * 0.919, -0.18 * (1. - x))
            });
            for i in 0..18u32 {
                let r = noise(seed.wrapping_add(517 + i));
                let length = 0.33 + 0.77 * r;
                self.patch(
                    4,
                    21,
                    if i % 3 == 0 {
                        (0.755, 0.995)
                    } else {
                        (0.505, 0.745)
                    },
                    |cut, u, t| {
                        let x = orient(u) * 2. - 1.;
                        let q = -0.096 * r * fade(0., 0.37, t)
                            + 0.023 * x * (1. - 0.96 * t)
                            + 0.017 * t;
                        cut.wave(side, q, t * length, 0.056 * (PI * t).sin() + 0.03 * r)
                    },
                );
            }
            // A few long strands leave the curve high and curl back into it.
            for i in 0..15u32 {
                let r = noise(seed.wrapping_add(i + 1000));
                let drop = 0.08 + 0.082 * r;
                self.patch(4, 22, (0.505, 0.745), |cut, u, t| {
                    let x = orient(u) * 2. - 1.;
                    let mut p = cut.wave(
                        side,
                        0.025 * x + 0.012,
                        t * (0.55 + 0.18 * r),
                        0.012 + 0.046 * r,
                    );
                    p.y -= cut.radii.y * drop * (PI * t).sin() * (1. - 0.36 * x);
                    p.z += cut.radii.z * 0.025 * (PI * t).sin();
                    p
                });
            }
            for i in 0..90u32 {
                let random =
                    |n: u32| noise(seed.wrapping_add(i * 73 + n + if side > 0. { 701 } else { 0 }));
                let q = (i as f32 + random(0) * 0.69) / 90.;
                let width = 0.012 + 0.023 * random(1);
                let reach = 0.97 + 0.115 * random(2);
                let height = 0.021 + 0.067 * random(3);
                let skew = (random(4) - 0.5) * 0.083;
                let thin = i % 3 == 0;
                let region = if thin { (0.755, 0.995) } else { (0.505, 0.745) };
                self.patch(3, 27, region, |cut, u, t| {
                    let x = orient(u) * 2. - 1.;
                    let across =
                        q + x * width * (1. - 0.79 * fade(0.72, 1., t)) + skew * fade(0.58, 1., t);
                    let lift = height * (1. - 0.71 * x * x)
                        + if thin { 0.063 * (PI * t).sin() } else { 0. };
                    cut.wave(side, across, t * reach, lift)
                });
            }
        }
    }
}
