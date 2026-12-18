//! Short, densely curled hair. Grow from staggered rows over a padded
//! scalp. Each lock makes its own turns and breaks the outline near the rim.
use super::{Cut, PI, TAU, Vec3, fade, noise, vec3};

fn pitch(a: f32) -> f32 {
    let side = a.sin().atan2(a.cos()).abs();
    1.22 + 0.17 * fade(0.68, 1.25, side)
        + 0.86 * fade(1.58, 2.42, side)
        + 0.10 * fade(2.42, PI, side)
        + 0.031 * (7. * a).cos()
}

impl Cut {
    fn cushion(&self, a: f32, t: f32) -> (Vec3, Vec3) {
        let arc = pitch(a) * t + 0.004;
        let dir = vec3(a.sin() * arc.sin(), arc.cos(), a.cos() * arc.sin());
        let clump = ((dir.x * 17. + self.phase).sin() * (dir.z * 9. - dir.y * 12.).cos()
            + (dir.z * 24. + dir.x * 11. + self.phase).cos() * 0.35)
            * 0.038;
        let bulk = 0.102 + 0.205 * fade(-0.36, 0.86, dir.y) + clump;
        let volume = (1. - fade(0.73, 1., t)) * bulk;
        let mut p = dir * (1.018 + volume);
        p.y += p.y.min(0.) * 0.27;
        (self.centre + self.radii * p, dir)
    }

    pub(super) fn coils(&mut self, seed: u32) {
        for panel in 0..12 {
            self.patch(14, 27, (0.005, 0.495), |cut, u, t| {
                let a = (panel as f32 - u) * TAU / 12.;
                cut.cushion(a + 0.068 * (t * 47.).sin(), t).0
            });
        }
        let scale = self.radii.y / 0.089;
        for (row, count) in [11, 26, 38, 46, 54, 58, 59, 62, 66].into_iter().enumerate() {
            for i in 0..count {
                let random = |k: u32| noise(seed.wrapping_add(k + 139 * i + 14111 * row as u32));
                let a = (i as f32 + 0.5 * (row % 2) as f32 + 0.68 * random(1)) * TAU / count as f32;
                let t = (row as f32 + 0.28 + 0.60 * random(2)) / 9.;
                let (base, out) = self.cushion(a, t);
                let right = vec3(a.cos(), 0., -a.sin());
                let up = out.cross(right);
                let radius = 0.0035 + 0.0068 * random(3);
                let slope = random(9) * TAU;
                let axis = right * slope.cos() + up * slope.sin();
                let twisted = out.cross(axis);
                let tip = (0.55 + 0.79 * random(10)) * if random(11) > 0.5 { 1. } else { -1. };
                let offset = |v: f32, phase: f32| {
                    let turn = phase + 0.22 * (slope + PI * 2. * v).sin();
                    let lean = tip + 0.25 * (v * PI * 2. + slope).cos();
                    let minor = twisted * lean.cos() + out * lean.sin();
                    axis * turn.cos() + minor * (turn.sin() * (0.64 + 0.45 * random(12)))
                };
                let start = random(4) * TAU;
                let lift = 0.012 + 0.011 * random(5);
                let tilt = (random(6) - 0.5) * 0.028;
                let size = 0.0049 + random(7) * 0.0043;
                let turns = 1.12 + 0.71 * random(8);
                let phase = if i % 2 == 0 { 1. } else { -1. };
                let curve = |v: f32| {
                    let turn = start + phase * v * turns * TAU;
                    let coil = offset(v, turn) * radius;
                    let h = lift * fade(0., 0.8, v) - 0.004 - 0.006 * fade(0.84, 1., v);
                    base + scale
                        * (out * h + coil + right * tilt * v
                            - up * v * (0.003 + 0.014 * random(13)))
                };
                // Roll each ribbon towards the viewer above it, and fade the
                // tips into the gaps between the next row of curls.
                self.patch(2, 23, (0.505, 0.745), |_, u, v| {
                    let turn = start + phase * v * turns * TAU;
                    let x = phase * (u * 2. - 1.);
                    let across = offset(v, turn).lerp(right * turn.cos() + up * turn.sin(), 0.11);
                    let width = size * (1. - 0.78 * fade(0.71, 1., v));
                    curve(v) + scale * width * (across * x + out * (0.54 - 0.56 * x * x))
                });
                if i % 3 != 1 {
                    self.patch(
                        1,
                        17,
                        if i % 3 == 2 {
                            (0.505, 0.745)
                        } else {
                            (0.755, 0.995)
                        },
                        |_, u, v| {
                            let turn = start + phase * v * turns * TAU;
                            let x = 0.002 + 0.005 * u;
                            curve(v)
                                + scale * (offset(v, turn) * x + out * (0.009 * (PI * v).sin()))
                        },
                    );
                }
            }
        }
    }
}
