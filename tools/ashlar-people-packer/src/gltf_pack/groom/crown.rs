//! Three locks cross in a loop that runs over the top of the head
//! from behind the ears. A separate strand catches loose ends at the nape.
use super::{Cut, PI, TAU, Vec3, fade, noise, vec3};

impl Cut {
    pub(super) fn crown(&mut self, seed: u32) {
        let centre = self.centre;
        let radii = self.radii;
        let phase = self.phase;
        let scale = radii.y / 0.089;
        let frame = |t: f32| {
            let turn = TAU * t;
            let line = 0.36 + 0.614 * turn.cos() + 0.041 * (turn * 2. + phase).sin();
            let normal = vec3(turn.sin() * line.cos(), line.sin(), turn.cos() * line.cos());
            let above = vec3(
                -turn.sin() * line.sin(),
                line.cos(),
                -turn.cos() * line.sin(),
            );
            let mut anchor = centre + radii * normal;
            anchor.y += 0.025 * normal.y.min(0.);
            anchor += normal * scale * (0.014 + 0.0017 * (turn * 9. + phase).cos());
            (anchor, normal, above)
        };
        for lock in 0..3 {
            let path = |t: f32| {
                let (anchor, out, across) = frame(t);
                let a = phase + TAU * (lock as f32 / 3. + 5. * t);
                anchor + scale * (across * 0.0119 * a.cos() + out * 0.0054 * (a * 2.).sin())
            };
            self.lock(165, Vec3::Y, path, |t| {
                scale * (0.0089 + 0.0009 * (TAU * 6. * t + phase).sin())
            });
            // Wisps run with the plait, then spring out over the next crossing.
            for i in 0..28u32 {
                let r = |n| noise(seed.wrapping_add(i * 79 + n + lock * 3487));
                let offset = (r(0) - 0.5) * 0.015;
                let begin = (i as f32 + r(1)) / 28.;
                self.patch(2, 12, (0.755, 0.995), |_, u, t| {
                    let at = begin + t * (0.046 + r(2) * 0.042);
                    let (_, out, across) = frame(at);
                    path(at)
                        + scale
                            * (out * (0.006 + (0.002 + 0.005 * r(3)) * (PI * t).sin())
                                + across * (offset + (u - 0.5) * 0.006))
                });
            }
        }
        for i in 0..6 {
            let side = if i % 2 == 0 { 1. } else { -1. };
            let z = 0.017 + 0.004 * (i / 2) as f32;
            let path = |t: f32| {
                let turn = PI + side * (t - 0.34) * 1.26;
                let pitch = -0.49 + 0.48 * fade(0., 0.97, t) + 0.037 * (turn * 5. + phase).sin();
                let normal = vec3(
                    turn.sin() * pitch.cos(),
                    pitch.sin(),
                    turn.cos() * pitch.cos(),
                );
                let mut point =
                    centre + normal * radii + normal * scale * z * (1. - fade(0.76, 1., t));
                point.y += pitch * 0.025 + 0.011 * (i / 2) as f32;
                point
            };
            self.lock(28, Vec3::Y, path, |t| {
                scale * (0.002 + 0.008 * (PI * t).sin())
            });
        }
    }
}
