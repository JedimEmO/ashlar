use super::{HairGroomBuilder, PI, TAU, Vec3, append_spine_ribbon, hash_u32};

impl HairGroomBuilder {
    pub(super) fn side_parted_bob(&mut self, seed: u32) {
        let size = self.hull.rx / 0.085;
        // Each side starts along the same off-centre part from forehead to crown.
        // The guide leaves the skull at the temples, then curls under the jaw.
        for layer in 0..3 {
            for i in 0..98 {
                let noise = hash_u32(seed ^ (i * 337 + layer * 53));
                let phase = (i as f32 + noise * 0.7) / 98.;
                let raw = 0.89 + phase * (TAU - 1.78);
                let az = if raw > PI { raw - TAU } else { raw };
                let (_, edge) = self.hull.skull_pt(1.58, az, 0.);
                let root = Vec3::new(
                    -0.27 + 0.028 * layer as f32,
                    0.85,
                    0.90 * az.cos() + 0.24 + 0.07 * (noise - 0.5),
                )
                .normalize();
                let mut spine = Vec::with_capacity(21);
                for step in 0..=20 {
                    let v = step as f32 / 20.;
                    let t = (v / 0.61).min(1.);
                    let direction = (root.lerp(edge, t) + Vec3::Y * (PI * t).sin() * 0.28)
                        .normalize_or(Vec3::Y);
                    let drop = ((v - 0.48) / 0.52).clamp(0., 1.);
                    let inward = 0.014 * drop.powi(2);
                    let lift = (0.006 + 0.002 * layer as f32 + 0.009 * (PI * v).sin() - inward)
                        * size
                        * self.clip_scale;
                    let (mut p, normal) = self.hull.skull_pt(
                        direction.y.clamp(-1., 1.).acos(),
                        direction.x.atan2(direction.z),
                        lift,
                    );
                    p.y -= (0.121 + 0.022 * az.cos() + 0.007 * noise)
                        * size
                        * self.clip_scale
                        * drop.powf(1.28);
                    p.z += 0.008 * size * drop * az.cos();
                    let raw_p = p;
                    let (p, projected_n) = self
                        .hull
                        .project_outside(raw_p, 0.0025 * size * self.clip_scale);
                    let final_n = if p.distance_squared(raw_p) > 1e-10 {
                        projected_n
                    } else {
                        normal
                    };
                    spine.push((p, final_n));
                }
                self.ribbon(&spine, (0.016 + 0.003 * noise) * size, u32::from(layer > 0));
            }
        }
        // Sweep the front of the part diagonally across the upper forehead.
        for i in 0..46 {
            let t = i as f32 / 45.;
            let az = -0.9 + 1.96 * t;
            let noise = hash_u32(seed ^ (719 + i * 53));
            self.push_short_tapered_lock(
                0.35 + 0.26 * noise,
                -0.51 + az * 0.43,
                self.hull.hairline_phi(az, false) + 0.13,
                az,
                0.07,
                0.007 * size,
                (0.002 + 0.025 * t * t) * size,
                0.013 * size,
                t * 3.,
                0.0018 * size,
                1,
                0.10,
                14,
            );
        }
    }

    fn ribbon(&mut self, spine: &[(Vec3, Vec3)], width: f32, atlas: u32) {
        append_spine_ribbon(
            spine,
            width,
            atlas,
            0.07,
            &mut self.positions,
            &mut self.uvs,
            &mut self.indices,
            &mut self.macro_normals,
        );
    }

    fn comb_to_tie(&mut self, seed: u32, size: f32, pole: Vec3) {
        for i in 0..136 {
            let noise = hash_u32(seed ^ (i * 277 + 71));
            let az = TAU * (i as f32 + 0.55 * noise) / 136. - PI;
            let nape = ((az.abs() - 1.45) / 0.85).clamp(0., 1.);
            let temple = ((az.abs() - 0.65) / 0.78).clamp(0., 1.);
            let above_ear = self
                .hull
                .rx
                .atan2(self.hull.ear_y + 0.024 * size - self.hull.skull_center.y);
            let edge = self.hull.hairline_phi(az, false);
            let phi = edge
                + (above_ear - edge) * temple
                + (2.22 - above_ear) * nape
                + 0.025 * (noise - 0.5);
            let (_, root) = self.hull.skull_pt(phi, az, 0.);
            let mut spine = Vec::with_capacity(17);
            for step in 0..=16 {
                let v = step as f32 / 16.;
                let crest = (PI * v).sin();
                let direction = (root.lerp(pole, v)
                    + Vec3::Y * crest * (0.18 + 0.42 * az.cos().max(0.))
                    + Vec3::X * root.x * crest * 0.30)
                    .normalize_or(Vec3::Y);
                let angle = direction.x.atan2(direction.z);
                let (p, n) = self.hull.skull_pt(
                    direction.y.clamp(-1., 1.).acos(),
                    angle,
                    (0.002 + 0.004 * crest + 0.002 * noise) * size * self.clip_scale,
                );
                spine.push((p, n));
            }
            self.ribbon(
                &spine,
                (0.012 + 0.005 * noise) * size,
                u32::from(i % 3 == 0),
            );
        }
    }

    pub(super) fn gathered_hair(&mut self, seed: u32, bun: bool) {
        let size = self.hull.rx / 0.085;
        let tie_phi: f32 = if bun { 1.65 } else { 1.06 };
        let (tie, pole) = self.hull.skull_pt(tie_phi, PI, 0.003 * size);
        self.comb_to_tie(seed, size, pole);
        let volume = size * self.clip_scale;
        for i in 0..72 {
            let noise = hash_u32(seed ^ (i * 179 + 23));
            let az = TAU * (i as f32 + noise * 0.5) / 72.;
            let mut spine = Vec::with_capacity(21);
            for step in 0..=20 {
                let v = step as f32 / 20.;
                let (offset, normal) = if bun {
                    // Wind around the back of an oblate knot. The strands turn back
                    // under the gathered roots so the nape has a closed silhouette.
                    let theta = az + v * 2.15;
                    let polar = 0.025 + 3.10 * v;
                    let normal = Vec3::new(
                        theta.cos() * polar.sin(),
                        theta.sin() * polar.sin(),
                        polar.cos(),
                    );
                    (
                        Vec3::new(
                            0.054 * normal.x,
                            0.048 * normal.y,
                            -0.035 + 0.039 * normal.z,
                        ),
                        normal,
                    )
                } else {
                    // The tail leaves the tie nearly horizontally, then falls under its own weight.
                    let theta = az + 0.48 * v + (5. * v + az).sin() * 0.16 * v;
                    let radius =
                        (0.011 + 0.024 * (PI * v).sin().max(0.).powf(0.7)) * (1. - 0.58 * v);
                    let axis = Vec3::new(
                        0.016 * v * v,
                        0.035 * (PI * v).sin() - 0.205 * v * v * (0.89 + 0.20 * noise),
                        -0.085 * (1. - (-4. * v).exp()) + 0.017 * v * v,
                    );
                    let tangent = Vec3::new(
                        0.032 * v,
                        0.035 * PI * (PI * v).cos() - 0.41 * v,
                        -0.34 * (-4. * v).exp() + 0.034 * v,
                    )
                    .normalize_or(-Vec3::Y);
                    let normal = (Vec3::X * theta.cos() + tangent.cross(Vec3::X) * theta.sin())
                        .normalize_or(Vec3::X);
                    (axis + normal * radius, normal)
                };
                let raw_p = tie + offset * volume;
                let (safe, pushed_n) = self.hull.project_outside(raw_p, 0.0015 * volume);
                let out_n = if safe.distance_squared(raw_p) > 1e-10 {
                    pushed_n
                } else {
                    normal
                };
                spine.push((safe, out_n));
            }
            self.ribbon(
                &spine,
                (0.012 + noise * 0.004) * volume,
                u32::from(i % 4 == 0),
            );
        }
        self.face_framing(seed, size, bun);
    }

    fn face_framing(&mut self, seed: u32, size: f32, bun: bool) {
        for side in [-1., 1.] {
            for i in 0..26 {
                let t = i as f32 / 25.;
                let noise = hash_u32(seed ^ (i * 117 + 853));
                // Fine tips finish at the temple and cover the roots of the pulled-back crown.
                let az = side * (0.10 + 1.45 * t);
                self.push_short_tapered_lock(
                    0.58 + 0.27 * t,
                    az * 0.65,
                    self.hull.hairline_phi(az, false) + 0.08 * t,
                    az,
                    0.04,
                    0.003 * size,
                    0.,
                    (0.005 + 0.003 * noise) * size,
                    t * 4.,
                    0.0008 * size,
                    2,
                    0.03,
                    10,
                );
            }
            let count = if bun { 19 } else { 7 };
            for i in 0..count {
                let t = i as f32 / (count - 1) as f32;
                let asymmetry = if side > 0. { 1. } else { 0.82 };
                let start = if bun {
                    0.25 + 0.58 * t
                } else {
                    0.94 + 0.18 * t
                };
                let end = if bun {
                    1.03 + 0.38 * t
                } else {
                    1.31 + 0.23 * t
                };
                let length = if bun {
                    (0.077 + 0.032 * t) * asymmetry
                } else {
                    0.015 + 0.018 * t
                };
                self.push_short_tapered_lock(
                    0.68 + t * 0.09,
                    side * start,
                    1.56,
                    side * end,
                    0.09,
                    0.008 * size,
                    length * size,
                    (0.006 + 0.003 * t) * size,
                    1.1 + 0.8 * t,
                    (if bun { 0.008 } else { 0.002 }) * size,
                    if i % 4 == 0 { 1 } else { 2 },
                    side * 0.15,
                    15,
                );
            }
        }
    }
}
