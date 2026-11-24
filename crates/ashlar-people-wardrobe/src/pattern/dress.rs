//! Sleeveless dresses cut on the fitted torso and joined to a draped skirt.

use super::{ClosureCut, Cut, FittingSkin, JacketPattern, Panels, Point};
use crate::{BodyProfile, TailoredOutput, surface::RaySurface};
use ashlar_people::{BakedMesh, BodyRegion, BodyRegionMask, MaterialBinding, MaterialParam};
use glam::{FloatExt, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_2, PI};

/// Shape of the front opening.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DressNeckline {
    /// Straight neckline between wide shoulder straps.
    Square,
    /// Two diagonal edges meeting at the sternum.
    Plunge,
    /// A higher neckline with a separate teardrop opening below it.
    Keyhole,
}

/// Dress dimensions in metres on a 1.75 m body. Straps and cutouts follow the fitted skin.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DressPattern {
    /// Front panel shape.
    pub neckline: DressNeckline,
    /// Vertical drop from the shoulder to the centre front edge.
    pub front_drop_m: f32,
    /// Vertical drop from the shoulder to the centre back edge.
    pub back_drop_m: f32,
    /// Width across each shoulder.
    pub strap_width_m: f32,
    /// Clearance from skin to the bodice in metres at 1.75 m stature.
    pub ease_m: f32,
    /// Gap between the skirt waist and the lower edge of the bodice.
    pub midriff_m: f32,
    /// Length of the gathered upper-arm sleeves. Zero leaves the arms bare.
    pub sleeve_m: f32,
    /// How far the cloth bridges the underbust hollow towards a straight drop to the waist (0 to 1).
    pub bodice_drape: f32,
    /// Waist to back hem.
    pub skirt_length_m: f32,
    /// Extra width beyond the hip at each side of the hem.
    pub flare_m: f32,
    /// Depth of the folds at the hem.
    pub fold_depth_m: f32,
}

impl Default for DressPattern {
    fn default() -> Self {
        Self::sundress()
    }
}

impl DressPattern {
    /// Square-neck linen sundress with a full gathered skirt.
    pub const fn sundress() -> Self {
        Self {
            ease_m: 0.008,
            bodice_drape: 0.,
            midriff_m: 0.,
            sleeve_m: 0.,
            neckline: DressNeckline::Square,
            front_drop_m: 0.145,
            back_drop_m: 0.155,
            strap_width_m: 0.041,
            skirt_length_m: 0.59,
            flare_m: 0.101,
            fold_depth_m: 0.021,
        }
    }

    /// Bias-cut slip with thin straps, a plunging front and a low back.
    pub const fn slip() -> Self {
        Self {
            ease_m: 0.008,
            bodice_drape: 0.,
            midriff_m: 0.,
            sleeve_m: 0.,
            neckline: DressNeckline::Plunge,
            front_drop_m: 0.236,
            back_drop_m: 0.245,
            strap_width_m: 0.015,
            skirt_length_m: 0.67,
            flare_m: 0.044,
            fold_depth_m: 0.010,
        }
    }

    /// Short A-line dress with a bound teardrop opening at the chest.
    pub const fn keyhole() -> Self {
        Self {
            ease_m: 0.008,
            bodice_drape: 0.,
            midriff_m: 0.,
            sleeve_m: 0.,
            neckline: DressNeckline::Keyhole,
            front_drop_m: 0.071,
            back_drop_m: 0.110,
            strap_width_m: 0.054,
            skirt_length_m: 0.40,
            flare_m: 0.072,
            fold_depth_m: 0.014,
        }
    }

    /// Fit the dress over the body and optional leg garment. The binding takes its own material.
    pub fn build(
        self,
        name: &str,
        profile: &BodyProfile<'_>,
        fabric: MaterialBinding,
        binding: MaterialBinding,
        legs: Option<&BakedMesh>,
    ) -> TailoredOutput {
        self.build_separates(name, profile, fabric.clone(), fabric, binding, legs)
    }

    /// Fit the bodice and skirt with separate fabric bindings.
    pub fn build_separates(
        self,
        name: &str,
        profile: &BodyProfile<'_>,
        bodice_fabric: MaterialBinding,
        skirt_fabric: MaterialBinding,
        binding: MaterialBinding,
        legs: Option<&BakedMesh>,
    ) -> TailoredOutput {
        const COLS: usize = 40;
        const ROWS: usize = 32;
        let cut = Cut::new(
            profile,
            JacketPattern {
                closure: ClosureCut::Laced,
                ease_m: self.ease_m.clamp(0.0025, 0.022),
                skirt_length_m: self.skirt_length_m.clamp(0.12, 1.1),
                flare_m: self.flare_m.clamp(0.0, 0.30),
                fold_depth_m: self.fold_depth_m.clamp(0.0, 0.06),
                vent_fraction: 0.,
                ..JacketPattern::robe()
            },
        );
        let coverage = BodyRegionMask::TORSO
            .with(BodyRegion::ShoulderL)
            .with(BodyRegion::ShoulderR)
            .with(BodyRegion::Pelvis)
            .with(BodyRegion::Neck);
        let rays = RaySurface::new(profile, coverage);
        let skin = FittingSkin::body(profile, coverage);
        let hip_surface = RaySurface::new(
            profile,
            BodyRegionMask::TORSO.union(BodyRegionMask::UPPER_LEGS),
        );
        let ribs = &cut.sections[3];
        let scale = cut.scale;
        let shoulder = profile.bone_pos(&["upperarm_l"], Vec3::new(0.12, 0.80, 0.0));
        let height = shoulder.y + 0.038 * scale - cut.waist;
        let strap_center = (0.70 * shoulder.x.abs())
            .max(0.089 * scale)
            .min(ribs.width * 0.82);
        let half_width = 0.5 * self.strap_width_m.clamp(0.009, 0.075) * scale;
        let bodice = Bodice {
            bust_line: (self.bodice_drape > 0.).then(|| BustLine::measure(&cut, &hip_surface)),
            pattern: self,
            cut: &cut,
            height,
            strap_center,
            half_width,
            shoulder,
            rays,
            skin,
            hips: &hip_surface,
        };
        let mut panels = Panels::default();
        let mut edging = Panels::default();

        for front in [true, false] {
            for side in [-1., 1.] {
                let face = if front { 1. } else { -1. };
                let reverse = side * face < 0.;
                let sample = |u, v, lift| bodice.point(shoulder_column(u), v, front, side, lift);
                panels.patch(COLS, ROWS, reverse, |u, v| {
                    let pt = sample(u, v, 0.);
                    let uv = Vec2::new(
                        side * (if front {
                            shoulder_column(u)
                        } else {
                            2. - shoulder_column(u)
                        }) * 0.52,
                        (cut.waist - pt.p.y) / (0.52 * scale),
                    );
                    (pt, uv)
                });
                // Bind the free edges, leaving the shoulder seam flat.
                for (start, end, columns) in [(0., 0.5, COLS / 2), (0.625, 1., 3 * COLS / 8)] {
                    edging.grid(columns, 1, reverse, |u, v| {
                        sample(start.lerp(end, u), 0.981 + 0.019 * v, 0.0012)
                    });
                }
                if front && self.neckline == DressNeckline::Keyhole {
                    edging.grid(1, 16, reverse, |u, v| {
                        sample(0.015 * u, 0.49 + 0.42 * v, 0.0012)
                    });
                }
                if self.neckline == DressNeckline::Square {
                    edging.grid(COLS, 2, reverse, |u, v| {
                        sample(u, 2. * v / ROWS as f32, 0.0011)
                    });
                }
            }
        }
        if self.sleeve_m > 0. {
            for side in [-1., 1.] {
                gathered_sleeve(&bodice, side, self.sleeve_m, &mut panels, &mut edging);
            }
        }
        let (skirt, sim) = cut.skirt(name, skirt_fabric, legs, Some(&hip_surface));
        TailoredOutput {
            meshes: vec![
                panels.finish_sewn(
                    format!("{name}_upper"),
                    bodice_fabric.with_param("repeat_v", MaterialParam::Bool(true)),
                ),
                edging.finish(format!("{name}_binding"), binding),
                skirt,
            ],
            cloth: vec![sim],
        }
    }
}

// A separate sleeve held above the biceps by elastic and gathered into a narrow cuff.
fn gathered_sleeve(
    bodice: &Bodice<'_, '_, '_>,
    side: f32,
    length_m: f32,
    cloth: &mut Panels,
    binding: &mut Panels,
) {
    let profile = bodice.cut.profile;
    let (joint, elbow, shoulder_region, arm_region) = if side > 0. {
        (
            "upperarm_l",
            "lowerarm_l",
            BodyRegion::ShoulderL,
            BodyRegion::UpperArmL,
        )
    } else {
        (
            "upperarm_r",
            "lowerarm_r",
            BodyRegion::ShoulderR,
            BodyRegion::UpperArmR,
        )
    };
    let shoulder = profile.bone_pos(&[joint], Vec3::new(0.12 * side, 0.80, 0.0));
    let elbow = profile.bone_pos(&[elbow], Vec3::new(0.23 * side, 0.68, 0.0));
    let axis = (elbow - shoulder).normalize_or_zero();
    let joint = profile.bone(&[joint]);
    let forward = (Vec3::Z - axis * axis.z).normalize_or_zero();
    let across = axis.cross(forward);
    let sleeve_mask = arm_region.bit().with(shoulder_region);
    let surface = RaySurface::new(profile, sleeve_mask);
    let skin = FittingSkin::body(profile, sleeve_mask.union(BodyRegionMask::TORSO));
    let scale = profile.height / 1.75;
    let sample = |u: f32, v: f32, offset: f32| {
        let angle = u * 2. * PI;
        let (s, c) = angle.sin_cos();
        let dir = forward * c + across * s;
        let length = (length_m.clamp(0.055, 0.20) * scale).min(0.68 * elbow.distance(shoulder));
        let cap = (dir.x * side).max(0.).powi(2);
        let center = shoulder + axis * ((0.075 - 0.045 * cap * (1. - v)) * scale + length * v);
        let arm = surface
            .radius(center, dir, 0.14 * scale)
            .unwrap_or(0.05 * scale);
        let puff =
            (v * PI).sin().max(0.).powf(0.65) * (0.011 + 0.0045 * (8. * angle - 1.8 * v).cos());
        let mut point = Point::rigid(
            center + dir * (arm + scale * (0.003 + puff + offset)),
            joint,
        );
        skin.fit(&mut point, (0.0035 + offset) * scale, 1.);
        point
    };
    // Carry the gathered cap from the upper arm to the shoulder strap.
    cloth.grid(12, 10, side < 0., |u, v| {
        let front = u < 0.5;
        let crest = bodice.point(0.61, 1. - (2. * u - 1.).abs() * 0.070, front, side, 0.0006);
        let sleeve = sample(
            if side > 0. { 0.75 } else { 0.25 } - side * (u - 0.5) * 0.28,
            0.,
            0.,
        );
        if v <= 0. {
            return crest;
        }
        if v >= 1. {
            return sleeve;
        }
        let mut p = crest.p.lerp(sleeve.p, v);
        // Project down onto the deltoid so the bridge clears the shoulder in profile.
        let overhead = p + Vec3::Y * (0.10 * scale);
        if let Some(hit) = surface.radius(overhead, -Vec3::Y, 0.18 * scale) {
            p.y += ((0.104 * scale) - hit).max(0.);
        }
        let mut point = Point::rigid(p, joint);
        skin.fit(&mut point, 0.004 * scale, 1.);
        point
    });
    cloth.grid(48, 16, false, |u, v| sample(u, v, 0.));
    binding.grid(48, 3, false, |u, v| sample(u, 0.94 + 0.06 * v, 0.001));
}

// The edges turn from the back and armhole onto the shoulder in a few millimetres.
// Concentrate columns at either side of the strap so a triangle cannot cut across the turn.
fn shoulder_column(u: f32) -> f32 {
    if u < 0.5 {
        0.5 * (1. - (1. - 2. * u).powi(2))
    } else if u > 0.625 {
        0.625 + 0.375 * ((u - 0.625) / 0.375).powi(2)
    } else {
        u
    }
}

// Frontmost points across the chest, sampled once for the entire bodice.
struct BustLine([Option<Vec3>; 33]);

impl BustLine {
    fn measure(cut: &Cut<'_, '_>, skin: &RaySurface) -> Self {
        let ribs = &cut.sections[3];
        Self(std::array::from_fn(|i| {
            let x = ribs.width * (i as f32 / 16. - 1.);
            (0..=12)
                .filter_map(|j| {
                    let y = cut.pit + (j as f32 * 0.013 - 0.12) * cut.scale;
                    let origin = Vec3::new(x, y, ribs.center_z + 0.36 * cut.scale);
                    skin.radius(origin, -Vec3::Z, 0.35 * cut.scale)
                        .map(|d| origin - Vec3::Z * (d - 0.009 * cut.scale))
                })
                .max_by(|a, b| a.z.total_cmp(&b.z))
        }))
    }

    fn sample(&self, relative_x: f32) -> Option<Vec3> {
        let column = ((relative_x + 1.) * 16.).clamp(0., 32.);
        let i = column.floor() as usize;
        Some(self.0[i]?.lerp(self.0[(i + 1).min(32)]?, column.fract()))
    }

    #[allow(clippy::too_many_arguments)]
    fn drape(
        &self,
        p: &mut Vec3,
        width: f32,
        waist: Vec3,
        hem_y: f32,
        facing: f32,
        scale: f32,
        amount: f32,
    ) {
        let Some(mut bust) = self.sample(p.x / width) else {
            return;
        };
        // A continuous panel spans the small hollow between the breasts.
        let inner = (1. - (p.x / (0.48 * width)).powi(2)).max(0.);
        if inner > 0.
            && let (Some(l), Some(r)) = (self.sample(-0.48), self.sample(0.48))
        {
            let across = (0.5 + p.x / (0.96 * width)).clamp(0., 1.);
            bust.z += (l.z.lerp(r.z, across) - bust.z).max(0.) * inner * 0.70;
        }
        let along = ((p.y - waist.y) / (bust.y - waist.y).max(0.001)).clamp(0., 1.);
        let bridge = waist.z.lerp(bust.z, along);
        let release = (1. - (p.y - bust.y).max(0.) / (0.047 * scale)).clamp(0., 1.);
        let from_hem = ((p.y - hem_y) / (0.032 * scale)).clamp(0., 1.);
        let side = (facing / 0.54).clamp(0., 1.);
        p.z += (bridge - p.z).max(0.)
            * amount.clamp(0., 1.)
            * release
            * from_hem
            * side
            * side
            * (3. - 2. * side);
    }
}

struct Bodice<'a, 'b, 'c> {
    bust_line: Option<BustLine>,
    pattern: DressPattern,
    cut: &'a Cut<'b, 'c>,
    height: f32,
    strap_center: f32,
    half_width: f32,
    shoulder: Vec3,
    rays: RaySurface,
    skin: FittingSkin<'b>,
    hips: &'a RaySurface,
}

impl Bodice<'_, '_, '_> {
    // Reserve columns over the shoulder so even a narrow strap has an unbroken seam.
    fn edge(&self, u: f32, front: bool) -> (f32, f32) {
        let inner = self.strap_center - self.half_width;
        let outer = self.strap_center + self.half_width;
        if u <= 0.5 {
            let t = 2. * u;
            let remaining = match (front, self.pattern.neckline) {
                (true, DressNeckline::Square) => (1. - t.powi(8)).max(0.).sqrt(),
                (true, DressNeckline::Plunge) => 1. - t,
                _ => (1. - t * t).max(0.).sqrt(),
            };
            let drop = if front {
                self.pattern.front_drop_m
            } else {
                self.pattern.back_drop_m
            };
            (inner * t, remaining * drop)
        } else if u <= 0.625 {
            (inner.lerp(outer, (u - 0.5) * 8.), 0.)
        } else {
            let t = (u - 0.625) / 0.375;
            let armhole_depth = (self.height + self.cut.waist - self.cut.pit) / self.cut.scale;
            (
                // Keep columns close in angle where the panels turn around the ribs.
                outer.lerp(self.cut.sections[3].width, t * (2. - t)),
                armhole_depth * (t * (2. - t)).sqrt() + 0.026 * t * t,
            )
        }
    }

    // The inner arm can obscure the side of the chest in the bind pose.
    // Cast against the torso alone before transferring the skin weights.
    fn clear_side_wall(&self, p: &mut Vec3, side: f32, ease: f32, amount: f32) {
        let scale = self.cut.scale;
        let axis = Vec3::X * side;
        let start = *p + axis * (0.20 * scale);
        if let Some(depth) = self.hips.radius(start, -axis, 0.25 * scale) {
            *p += axis * (0.203 * scale + ease - depth).max(0.) * amount;
        }
    }

    fn point(&self, u: f32, v: f32, front: bool, side: f32, lift: f32) -> Point {
        let cut = self.cut;
        let ribs = &cut.sections[3];
        let height = self.height;
        let scale = cut.scale;
        let face = if front { 1. } else { -1. };
        let (x, drop) = self.edge(u, front);
        let top = (height - drop.clamp(0., 0.35) * scale).max(0.035 * scale);
        let hem = (self.pattern.midriff_m.clamp(0., 0.16) * scale).min(top * 0.75);
        let y = cut.waist + hem.lerp(top, v);
        let hole_t = ((v - 0.49) / 0.42).clamp(0., 1.);
        let gap = if front && self.pattern.neckline == DressNeckline::Keyhole {
            0.035
                * scale
                * (PI * hole_t).sin().max(0.).powf(0.72)
                * (1.25 - 0.58 * hole_t)
                * (1. - 2. * u).max(0.)
        } else {
            0.
        };
        let angle = ((x + gap) / ribs.width).clamp(0., 1.).asin();
        let radial = if u >= 1. {
            Vec3::X * side
        } else {
            Vec3::new(angle.sin() * side, 0., angle.cos() * face)
        };
        let at_waist = cut.waist_point(radial.x.atan2(radial.z), Some(self.hips));
        let lower = ((y - cut.waist) / (cut.pit - cut.waist)).clamp(0., 1.);
        let high = ((y - cut.pit) / (cut.waist + height - cut.pit)).clamp(0., 1.);
        // Rotate the projection up over the shoulder. Front and back share the
        // same position, projection direction and skin weights at its crest.
        let shoulder_angle = high * FRAC_PI_2;
        let nominal = Vec3::new(
            at_waist.x.lerp(radial.x * ribs.width, lower),
            y,
            at_waist
                .z
                .lerp(ribs.center_z + radial.z * ribs.depth, lower),
        );
        let center = Vec3::new(0., y, cut.sections[0].center_z.lerp(ribs.center_z, lower));
        let outward = (nominal - center).normalize_or(radial);
        let ease = cut.pattern.ease_m * scale;
        let fit = ((y - cut.waist) / (0.045 * scale)).clamp(0., 1.);
        let lower_surface = || {
            // Preserve the strap's chest position when the back flattens below the
            // scapula. A radial projection here would pull the strap towards the side seam.
            let below_chest = ((cut.pit - y) / (0.085 * scale)).clamp(0., 1.);
            let lateral = ((radial.x.abs() - 0.72) / 0.23).max(below_chest);
            let radial_hit = || {
                self.hips
                    .radius(center, outward, nominal.distance(center) + 0.045 * scale)
                    .map_or(nominal, |hit| center + outward * (hit + ease))
            };
            if lateral >= 1. {
                return radial_hit();
            }
            let axis = Vec3::Z * face;
            let start = Vec3::new(nominal.x, y, center.z) + axis * 0.32 * scale;
            let Some(depth) = self.hips.radius(start, -axis, 0.39 * scale) else {
                return radial_hit();
            };
            let sagittal = start - axis * (depth - ease);
            if lateral <= 0. {
                sagittal
            } else {
                sagittal.lerp(radial_hit(), lateral)
            }
        };
        let direction = Vec3::new(0., shoulder_angle.sin(), face * shoulder_angle.cos());
        let surface = if high > 0. {
            // Sweep the strap over the shoulder from above.
            let pivot = Vec3::new(nominal.x, cut.pit, self.shoulder.z);
            let origin = pivot + direction * (0.33 * scale);
            let shoulder_pt = self
                .rays
                .radius(origin, -direction, 0.38 * scale)
                .map_or_else(lower_surface, |hit| origin - direction * (hit - ease));
            let blend = (high / 0.22).min(1.);
            if blend < 1. {
                lower_surface().lerp(shoulder_pt, blend)
            } else {
                shoulder_pt
            }
        } else {
            lower_surface()
        };
        let mut pt = cut.body_point(nominal.lerp(surface, fit));
        if front && let Some(line) = &self.bust_line {
            line.drape(
                &mut pt.p,
                ribs.width,
                at_waist,
                cut.waist + hem,
                radial.z,
                scale,
                self.pattern.bodice_drape,
            );
        }
        if u > 0.5 && pt.p.y > cut.pit - 0.045 * scale {
            let lateral = ((u - 0.5) * 8.).clamp(0., 1.);
            self.clear_side_wall(&mut pt.p, side, ease, lateral);
        }
        self.skin.fit(&mut pt, ease, fit);
        pt.p += outward.lerp(direction, high).normalize_or(outward) * (lift * scale);
        pt
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar_people::{CharacterSpec, PbrFallback, build_synthetic_pack, generate_character};

    #[test]
    fn cropped_draped_panels_share_side_seam_positions_and_skinning() {
        let pack = build_synthetic_pack();
        let mut spec = CharacterSpec::default();
        spec.body_sculpt.bust_volume = 0.8;
        let body = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("bake body");
        let profile = BodyProfile::build(
            &pack.mesh,
            &body.deformed_canonical_positions,
            &body.skeleton,
        );
        let cut = DressPattern {
            bodice_drape: 1.,
            midriff_m: 0.08,
            ease_m: 0.004,
            ..DressPattern::sundress()
        };
        let cloth = MaterialBinding::new("cloth:linen", PbrFallback::default());
        let top = &cut
            .build("test", &profile, cloth.clone(), cloth, None)
            .meshes[0];
        let panel = top.positions.len() / 4;
        for side in 0..2 {
            for row in 0..33 {
                let front = panel * side + (row + 1) * 41 - 1;
                let back = front + 2 * panel;
                assert!(top.positions[front].distance(top.positions[back]) < 1e-5);
                assert_eq!(top.joint_indices[front], top.joint_indices[back]);
                assert_eq!(top.joint_weights[front], top.joint_weights[back]);
                assert!(top.normals[front].dot(top.normals[back]) > 0.99);
            }
        }
    }
}
