//! Fitted boot uppers, soles, greaves and articulated instep plates.

mod lacing;

use std::f32::consts::{PI, TAU};

use ashlar_people::{
    BakedMesh, BodyRegion, MaterialBinding, MaterialParam, compute_mikktspace_tangents,
    compute_smooth_normals,
};
use glam::{FloatExt, Vec2, Vec3};

use crate::{BodyProfile, TailoredOutput};

/// Shaft and cuff dimensions in metres at 1.75 m stature.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct BootPattern {
    /// Shaft height measured from the ground.
    pub height_m: f32,
    /// Depth of the turned top edge.
    pub cuff_m: f32,
    /// Add crossed leather laces to the front of an exposed shaft.
    pub laced: bool,
}

impl BootPattern {
    /// Low laced walking boots.
    pub const fn ankle() -> Self {
        Self {
            height_m: 0.20,
            cuff_m: 0.012,
            laced: true,
        }
    }
    /// Mid-calf field boots with a folded edge.
    pub const fn field() -> Self {
        Self {
            height_m: 0.34,
            cuff_m: 0.042,
            laced: true,
        }
    }
    /// Moulded deck boots: a plain shaft to above the ankle with a turned band, no laces.
    pub const fn deck() -> Self {
        Self {
            height_m: 0.24,
            cuff_m: 0.030,
            laced: false,
        }
    }
    /// Tall plain-front boots with a narrow top band.
    pub const fn riding() -> Self {
        Self {
            height_m: 0.43,
            cuff_m: 0.025,
            laced: false,
        }
    }

    pub(crate) fn shaft_fraction(self, greaves: bool) -> f32 {
        self.height_m.clamp(if greaves { 0.35 } else { 0.17 }, 0.46) / 1.75
    }
}
impl Default for BootPattern {
    fn default() -> Self {
        Self::field()
    }
}

impl BootPattern {
    /// Fit both boots, including the soles and optional articulated greaves.
    #[allow(clippy::too_many_lines, clippy::similar_names)]
    pub fn build(
        self,
        profile: &BodyProfile<'_>,
        armored_greaves: bool,
        leather_mat: MaterialBinding,
        metal_mat: Option<MaterialBinding>,
    ) -> TailoredOutput {
        let mut out = TailoredOutput::default();
        let scale = profile.height / 1.75;

        let mut pos = Vec::new();
        let mut uvs = Vec::new();
        let mut idx = Vec::new();
        let mut ji = Vec::new();
        let mut jw = Vec::new();

        let mut trim = crate::PanelMesh::default();
        let mut eyelets = crate::PanelMesh::default();
        let mut instep = crate::PanelMesh::default();
        let mut gr_pos = Vec::new();
        let mut gr_uvs = Vec::new();
        let mut gr_idx = Vec::new();
        let mut gr_ji = Vec::new();
        let mut gr_jw = Vec::new();

        for &is_left in &[true, false] {
            let side = if is_left { 1.0_f32 } else { -1.0_f32 };
            let foot_bone = profile.bone(if is_left { &["foot_l"] } else { &["foot_r"] });
            let calf_bone = profile.bone(if is_left {
                &["calf_l", "shin_l"]
            } else {
                &["calf_r", "shin_r"]
            });

            // Measure actual deformed foot & lower calf bounding box for this side!
            let mut fmin = Vec3::splat(f32::INFINITY);
            let mut fmax = Vec3::splat(f32::NEG_INFINITY);
            let mut any = false;
            let shin_reg = if is_left {
                BodyRegion::ShinL
            } else {
                BodyRegion::ShinR
            };
            for (q, &r) in profile
                .canonical
                .quads
                .iter()
                .zip(&profile.canonical.face_regions)
            {
                if r != BodyRegion::Feet && r != shin_reg {
                    continue;
                }
                for &vi in q {
                    let p = profile.deformed[vi as usize];
                    if p.x * side < -0.01 {
                        continue;
                    }
                    if r == BodyRegion::Feet || p.y < profile.min_y + 0.12 * profile.height {
                        fmin = fmin.min(p);
                        fmax = fmax.max(p);
                        any = true;
                    }
                }
            }
            let foot_center_x = if any {
                f32::midpoint(fmin.x, fmax.x)
            } else {
                side * 0.10 * scale
            };
            let heel_z = if any {
                fmin.z - 0.010 * scale
            } else {
                -0.06 * scale
            };
            let toe_z = if any {
                fmax.z + 0.014 * scale
            } else {
                0.16 * scale
            };
            let foot_half_w = if any {
                ((fmax.x - fmin.x) * 0.5 + 0.011 * scale).clamp(0.048 * scale, 0.072 * scale)
            } else {
                0.055 * scale
            };
            let ankle_z = heel_z.lerp(toe_z, 0.30);
            let ankle_r = (foot_half_w * 0.92).max(0.048 * scale);
            let boot_top_y = profile.min_y + self.shaft_fraction(armored_greaves) * profile.height;
            let ankle_y = profile.min_y + 0.068 * profile.height;
            let sole_h = 0.016 * scale;

            // 1. The foot of the boot, built over a last: a sole with a heel and a raised
            //    waist, a rounded toe box, an instep that climbs to the ankle and an
            //    upright heel counter.
            let segs = 28usize;
            let foot_len = toe_z - heel_z;
            let upper_y0 = profile.min_y + sole_h;
            let last = BootLast {
                center_x: foot_center_x,
                inward: -side,
                heel_z,
                toe_z,
                half_w: foot_half_w,
                upper_y0,
                ankle_y,
                ankle_back: ankle_z - ankle_r,
                ankle_front: ankle_z + ankle_r * 1.15,
                toe_frac: ((0.050 * scale - sole_h) / (ankle_y - upper_y0)).clamp(0.15, 0.6),
                cap_len: 0.030 * scale,
                scale,
            };
            // The waist of the sole lifts off the ground between the heel and the ball.
            let waist_lift = |z: f32| {
                let t = (z - heel_z) / foot_len;
                0.010 * scale * smoothstep(0.29, 0.34, t) * (1. - smoothstep(0.50, 0.66, t))
            };
            // A dark welt turns under the toe and closes the underside of the boot.
            trim.grid(40, 4, false, |u, v| {
                let row = (v * 4.).round() as usize;
                let w = [0.002, 0.99, 1.06, 1.06, 1.025][row];
                let y = [0., 0., 0.0025 * scale, sole_h, sole_h + 0.002 * scale][row];
                let mut p = last.sole_point(u * TAU, w);
                p.y = profile.min_y + y + if row < 3 { waist_lift(p.z) } else { 0. };
                crate::PanelVertex::rigid(p, foot_bone)
            });
            let base_v = pos.len() as u32;
            let toe_frac = last.toe_frac;
            let upper_fracs: Vec<f32> = [0., 0.35, 0.7, 0.92, 1.]
                .iter()
                .map(|k| k * toe_frac)
                .chain(
                    [0.12, 0.3, 0.5, 0.7, 0.87, 1.]
                        .iter()
                        .map(|g| toe_frac + g * (1. - toe_frac)),
                )
                .collect();
            let ring_count = 2 + upper_fracs.len();
            for ring in 0..ring_count {
                let v = ring as f32 / (ring_count - 1) as f32;
                for s in 0..=segs {
                    let u = (s as f32) / (segs as f32);
                    let theta = u * TAU;
                    let (point, w_calf) = match ring {
                        0 => {
                            let mut p = last.sole_point(theta, 1.045);
                            p.y = profile.min_y + waist_lift(p.z);
                            (p, 0.)
                        }
                        1 => {
                            let mut p = last.sole_point(theta, 1.045);
                            p.y = upper_y0;
                            (p, 0.)
                        }
                        _ => {
                            let f = upper_fracs[ring - 2];
                            (last.upper_point(f, theta), 0.45 * smoothstep(0.55, 1., f))
                        }
                    };
                    pos.push(point);
                    // Keep the dark sole at the bottom of the atlas. The seam
                    // at the ankle shares V with the first row of the shaft.
                    uvs.push(Vec2::new(u, 1.0 - v * 0.38));
                    ji.push([foot_bone, calf_bone, 0, 0]);
                    jw.push([1.0 - w_calf, w_calf, 0.0, 0.0]);
                }
            }
            let stride = (segs + 1) as u32;
            for r in 0..(ring_count - 1) as u32 {
                let r0 = base_v + r * stride;
                let r1 = r0 + stride;
                for s in 0..segs as u32 {
                    idx.extend_from_slice(&[
                        r0 + s,
                        r0 + s + 1,
                        r1 + s + 1,
                        r0 + s,
                        r1 + s + 1,
                        r1 + s,
                    ]);
                }
            }

            // Measure actual deformed shin centroid (x, z) and 92nd-percentile radius along the
            // boot shaft so boots stay sleekly fitted (no rain-bucket flare!) while never clipping
            // calves, trousers, or overlying steel greaves!
            let mut mid_pts: Vec<Vec3> = Vec::new();
            let mut top_pts: Vec<Vec3> = Vec::new();
            for (q, &r) in profile
                .canonical
                .quads
                .iter()
                .zip(&profile.canonical.face_regions)
            {
                if r != shin_reg {
                    continue;
                }
                for &vi in q {
                    let p = profile.deformed[vi as usize];
                    if p.x * side < -0.01 {
                        continue;
                    }
                    if p.y >= ankle_y && p.y <= boot_top_y + 0.02 * scale {
                        let t =
                            ((p.y - ankle_y) / (boot_top_y - ankle_y).max(0.05)).clamp(0.0, 1.0);
                        if t < 0.55 {
                            mid_pts.push(p);
                        } else {
                            top_pts.push(p);
                        }
                    }
                }
            }
            let measure_ring = |pts: &[Vec3], fb_x: f32, fb_z: f32, fb_r: f32| -> (f32, f32, f32) {
                if pts.is_empty() {
                    return (fb_x, fb_z, fb_r);
                }
                let n = pts.len() as f32;
                let cx = pts.iter().map(|p| p.x).sum::<f32>() / n;
                let cz = pts.iter().map(|p| p.z).sum::<f32>() / n;
                let mut rads: Vec<f32> = pts
                    .iter()
                    .map(|p| ((p.x - cx).powi(2) + (p.z - cz).powi(2)).sqrt())
                    .collect();
                rads.sort_by(f32::total_cmp);
                let p98 = rads[((rads.len() as f32) * 0.98).floor() as usize % rads.len()];
                (
                    cx,
                    cz,
                    (p98 + 0.012 * scale).clamp(fb_r * 0.85, fb_r * 1.48),
                )
            };
            let (mid_cx, mid_cz, calf_r_mid) =
                measure_ring(&mid_pts, foot_center_x, ankle_z, ankle_r * 1.06);
            let (top_cx, top_cz, calf_r_top) =
                measure_ring(&top_pts, foot_center_x, ankle_z, ankle_r * 1.18);
            let ring_center_and_r = |yf: f32| -> (f32, f32, f32) {
                let t = yf.clamp(0.0, 1.0);
                if t < 0.5 {
                    let s = t * 2.0;
                    (
                        foot_center_x.lerp(mid_cx, s),
                        ankle_z.lerp(mid_cz, s),
                        ankle_r.lerp(calf_r_mid, s),
                    )
                } else {
                    let s = (t - 0.5) * 2.0;
                    (
                        mid_cx.lerp(top_cx, s),
                        mid_cz.lerp(top_cz, s),
                        calf_r_mid.lerp(calf_r_top, s),
                    )
                }
            };

            // 2. Sleek contoured mid-calf leather shaft (tucked smoothly under greaves, or
            //    with a modest tailored folded cuff for adventurer boots!).
            let cuff_start = 1. - (self.cuff_m * scale / (boot_top_y - ankle_y)).clamp(0.05, 0.37);
            let mut shaft_rings_cuffed: Vec<(f32, f32, f32)> = (0..=10)
                .map(|k| {
                    let t = k as f32 / 10.;
                    (t * cuff_start, 0.98.lerp(1.03, t), 0.62.lerp(0.16, t))
                })
                .collect();
            shaft_rings_cuffed.extend([
                (cuff_start + 0.035, 1.07, 0.12),
                (1.00, 1.075, 0.04),
                (1.00, 0.98, 0.04),
                (cuff_start, 0.96, 0.14),
            ]);
            let shaft_rings_tucked: &[(f32, f32, f32)] = &[
                (0.0, 0.98, 0.62),
                (0.35, 0.99, 0.46),
                (0.70, 1.00, 0.28),
                (0.95, 1.00, 0.12),
            ];
            let shaft_rings: &[(f32, f32, f32)] = if armored_greaves {
                shaft_rings_tucked
            } else {
                &shaft_rings_cuffed
            };
            let s_base = pos.len() as u32;
            for &(yf, rs, vv) in shaft_rings {
                let y = ankle_y.lerp(boot_top_y, yf);
                let (rcx, rcz, measured_r) = ring_center_and_r(yf);
                let rx = measured_r * rs;
                let rz = measured_r * rs * 1.04;
                for s in 0..=segs {
                    let u = (s as f32) / (segs as f32);
                    let theta = u * TAU;
                    let (sn, cs) = theta.sin_cos();
                    // Leather creases where the ankle bends, deepest at the front and back.
                    let crease = if armored_greaves || yf >= cuff_start {
                        0.
                    } else {
                        let height = (y - ankle_y) / scale;
                        0.0035
                            * scale
                            * (-(height / 0.075).powi(2)).exp()
                            * (height / 0.011 + 1.6 * sn).sin()
                            * (0.35 + 0.65 * cs.abs())
                    };
                    // Use the actual top of the vamp for the first ring. A
                    // second ellipse at ankle height leaves a hole all around
                    // the shoe, which widens when the player lifts the heel.
                    let seam = pos[base_v as usize + (ring_count - 1) * (segs + 1) + s];
                    let shaft = Vec3::new(rcx + sn * (rx + crease), y, rcz + cs * (rz + crease));
                    let blend = smoothstep(0., 0.38, yf);
                    pos.push(if yf == 0. {
                        seam
                    } else {
                        seam.with_y(y).lerp(shaft, blend)
                    });
                    uvs.push(Vec2::new(u, vv));
                    let w_calf = calf_weight(yf * (boot_top_y - ankle_y), scale);
                    ji.push([foot_bone, calf_bone, 0, 0]);
                    jw.push([1.0 - w_calf, w_calf, 0.0, 0.0]);
                }
            }
            for r in 0..(shaft_rings.len() - 1) as u32 {
                let r0 = s_base + r * stride;
                let r1 = r0 + stride;
                for s in 0..segs as u32 {
                    idx.extend_from_slice(&[
                        r0 + s,
                        r0 + s + 1,
                        r1 + s + 1,
                        r0 + s,
                        r1 + s + 1,
                        r1 + s,
                    ]);
                }
            }

            if !armored_greaves {
                // Turn a lining down inside the shaft. The trouser leg
                // tucks inside it even when the leg tapers above the ankle.
                trim.grid(segs, 4, true, |u, v| {
                    let theta = u * TAU;
                    let (sn, cs) = theta.sin_cos();
                    let t = 0.99 - v * 0.49;
                    let (cx, cz, r) = ring_center_and_r(t);
                    let radius = r * (0.978 - 0.32 * v * v);
                    let calf = calf_weight(t * (boot_top_y - ankle_y), scale);
                    crate::PanelVertex {
                        p: Vec3::new(
                            cx + radius * sn,
                            ankle_y.lerp(boot_top_y, t),
                            cz + 1.04 * radius * cs,
                        ),
                        joints: [foot_bone, calf_bone, 0, 0],
                        weights: [1. - calf, calf, 0., 0.],
                    }
                });
            }
            if self.laced && !armored_greaves {
                let shaft = lacing::Shaft {
                    points: &pos[s_base as usize..],
                    stride: segs + 1,
                    bones: [foot_bone, calf_bone, 0, 0],
                    height: boot_top_y - ankle_y,
                    scale,
                    cuff: cuff_start,
                };
                shaft.lace(&mut trim, metal_mat.as_ref().map(|_| &mut eyelets));
            }

            // 3. Optional forged-metal front shin greave sitting strictly +7mm OUTSIDE the exact
            //    boot shaft contour at every height ring (zero brown leather poke-through!).
            if armored_greaves {
                // Each lame follows the vamp section beneath it, with a raised lower lip.
                for plate in 0..4 {
                    instep.patch(24, 6, false, |u, v| {
                        let run = (plate as f32 * 0.235 + v * 0.285).clamp(0., 1.);
                        let side = u * 2. - 1.;
                        let t = (run - 0.13 * side * side).clamp(0., 1.);
                        let ang = side * (1.62 + 0.51 * t);
                        let lip = 0.004 + 0.004 * (1. - v).powi(3);
                        let low = 0.022 * scale / (ankle_y - upper_y0);
                        let on_last = last.upper_point(low.lerp(1., t), ang);
                        let out = Vec3::new(ang.sin(), 0., ang.cos());
                        let p = Vec3::new(
                            on_last.x + out.x * lip * scale,
                            on_last.y + scale * (lip - 0.015 * (1. - run).powi(4)),
                            on_last.z + out.z * (lip + 0.004) * scale,
                        );
                        let calf = 0.45 * t;
                        (
                            crate::PanelVertex {
                                p,
                                joints: [foot_bone, calf_bone, 0, 0],
                                weights: [1. - calf, calf, 0., 0.],
                            },
                            Vec2::new(u, 0.25 + v * 0.50),
                        )
                    });
                }
                let g_segs = 30usize;
                let g_rings = 20usize;
                let g_base = gr_pos.len() as u32;
                let knee_y = profile
                    .bone_pos(
                        if is_left {
                            &["calf_l", "shin_l"]
                        } else {
                            &["calf_r", "shin_r"]
                        },
                        Vec3::new(0.085 * side, 0.28, 0.02),
                    )
                    .y;
                for r in 0..=g_rings {
                    let v = (r as f32) / (g_rings as f32);
                    let y = (ankle_y + 0.010 * scale).lerp(knee_y, v);
                    let yf_boot =
                        ((y - ankle_y) / (boot_top_y - ankle_y).max(0.05)).clamp(0.0, 1.0);
                    let (rcx, rcz, boot_r) = ring_center_and_r(yf_boot);
                    let knee_flare = if v > 0.82 {
                        (v - 0.82) * 0.032 * scale
                    } else {
                        0.0
                    };
                    let rx = boot_r + 0.007 * scale + knee_flare;
                    let rz = boot_r * 1.04 + 0.008 * scale + knee_flare;
                    for s in 0..=g_segs {
                        let u = (s as f32) / (g_segs as f32);
                        let theta = (u - 0.5) * PI * (1.15 + 0.17 * (v * PI).sin()); // wraps cleanly around front & sides of shin
                        let keel = (1.0 - (u - 0.5).abs() * 2.0).powf(2.2) * 0.009 * scale;
                        let (sn, cs) = theta.sin_cos();
                        let crest = cs.max(0.0);
                        let cap = ((v - 0.79) / 0.21).clamp(0., 1.);
                        let crest_y =
                            0.029 * scale * crest * crest * cap - 0.020 * scale * sn.abs() * cap;
                        let ankle_scoop = 0.016 * scale * sn.abs() * (1. - v).powi(5);
                        let knee_cup = scale * (0.019 * (PI * cap).sin() + 0.004 * v) * crest;
                        gr_pos.push(Vec3::new(
                            rcx + sn * rx,
                            y + crest_y + ankle_scoop,
                            rcz + cs * (rz + keel + knee_cup),
                        ));
                        gr_uvs.push(Vec2::new(u, 1.0 - v));
                        gr_ji.push([calf_bone, 0, 0, 0]);
                        gr_jw.push([1.0, 0.0, 0.0, 0.0]);
                    }
                }
                let g_stride = (g_segs + 1) as u32;
                for r in 0..g_rings as u32 {
                    let r0 = g_base + r * g_stride;
                    let r1 = r0 + g_stride;
                    for s in 0..g_segs as u32 {
                        gr_idx.extend_from_slice(&[
                            r0 + s,
                            r0 + s + 1,
                            r1 + s + 1,
                            r0 + s,
                            r1 + s + 1,
                            r1 + s,
                        ]);
                    }
                }
            }
        }

        let mut trim_mat = leather_mat.clone();
        let [red, green, blue, alpha] = trim_mat.fallback.base_color;
        let dye = [red * 0.39, green * 0.36, blue * 0.32];
        trim_mat.fallback.base_color = [dye[0], dye[1], dye[2], alpha];
        trim_mat
            .params
            .insert("dye".into(), MaterialParam::Color(dye));
        if trim_mat.material == "leather:boots" {
            trim_mat = trim_mat.with_param("panels", MaterialParam::Float(0.));
        }
        out.meshes
            .push(trim.finish("boot_welts_and_laces".into(), trim_mat));
        let mut normals = compute_smooth_normals(&pos, &idx);
        weld_normals(&pos, &mut normals);
        let tangents = compute_mikktspace_tangents(&pos, &normals, &uvs, &idx);
        out.meshes.push(BakedMesh {
            name: "leather_boots".into(),
            positions: pos,
            normals,
            tangents,
            uvs,
            indices: idx,
            joint_indices: ji,
            joint_weights: jw,
            morph_targets: Vec::new(),
            material: leather_mat,
            colors: Vec::new(),
        });

        if let Some(m_mat) = &metal_mat
            && !eyelets.points.is_empty()
        {
            out.meshes
                .push(eyelets.finish_sewn("boot_eyelets".into(), m_mat.clone()));
        }
        if armored_greaves && let Some(m_mat) = metal_mat {
            out.meshes
                .push(instep.finish("steel_sabatons".into(), m_mat.clone()));
            let gn = compute_smooth_normals(&gr_pos, &gr_idx);
            let gt = compute_mikktspace_tangents(&gr_pos, &gn, &gr_uvs, &gr_idx);
            out.meshes.push(BakedMesh {
                name: "steel_greaves".into(),
                positions: gr_pos,
                normals: gn,
                tangents: gt,
                uvs: gr_uvs,
                indices: gr_idx,
                joint_indices: gr_ji,
                joint_weights: gr_jw,
                morph_targets: Vec::new(),
                material: m_mat.with_param("double_sided", MaterialParam::Bool(true)),
                colors: Vec::new(),
            });
        }

        out
    }
}

/// The form a boot foot is built over, for one side.
struct BootLast {
    center_x: f32,
    /// Sign of the direction towards the other foot.
    inward: f32,
    heel_z: f32,
    toe_z: f32,
    half_w: f32,
    /// Height of the top of the sole.
    upper_y0: f32,
    ankle_y: f32,
    ankle_back: f32,
    ankle_front: f32,
    /// Height of the toe box as a fraction of the way from the sole to the ankle.
    toe_frac: f32,
    /// Distance over which the toe cap rounds back from the tip.
    cap_len: f32,
    scale: f32,
}

impl BootLast {
    /// Half width of the foot at `z`: narrow at the heel, widest at the ball, tapering to the toe.
    fn plan(&self, z: f32) -> f32 {
        let t = (z - self.heel_z) / (self.toe_z - self.heel_z);
        0.76.lerp(1.0, smoothstep(0.0, 0.62, t)) * 1.0.lerp(0.80, smoothstep(0.74, 1.0, t))
    }

    /// Sideways shift that points the toe towards the big toe.
    fn toe_shift(&self, z: f32) -> f32 {
        let t = (z - self.heel_z) / (self.toe_z - self.heel_z);
        self.inward * 0.007 * self.scale * smoothstep(0.55, 1.0, t)
    }

    /// A point on the outline of the sole at angle `theta` from the toe, `grow` times the
    /// size of the foot. Its height is left at zero.
    fn sole_point(&self, theta: f32, grow: f32) -> Vec3 {
        let (sn, cs) = theta.sin_cos();
        let mid = f32::midpoint(self.heel_z, self.toe_z);
        let z = mid + cs * (self.toe_z - self.heel_z) * 0.5 * grow;
        let across = sn.signum() * sn.abs().powf(0.85) * self.half_w * self.plan(z) * grow;
        Vec3::new(self.center_x + across + self.toe_shift(z), 0., z)
    }

    /// A point on the upper at angle `theta` from the toe, `f` of the way from the sole to
    /// the ankle.
    fn upper_point(&self, f: f32, theta: f32) -> Vec3 {
        let f = f.clamp(0., 1.);
        let front = if f <= self.toe_frac {
            let k = f / self.toe_frac;
            self.toe_z - self.cap_len * (1. - (1. - k * k).max(0.).sqrt())
        } else {
            // The top of the toe box runs nearly level, then the instep climbs steeply.
            let g = (f - self.toe_frac) / (1. - self.toe_frac);
            (self.toe_z - self.cap_len).lerp(self.ankle_front, g.powf(0.55))
        };
        let heel = self.heel_z + 0.004 * self.scale;
        let back = heel.lerp(self.ankle_back, f.powf(2.2));
        let (sn, cs) = theta.sin_cos();
        let z = f32::midpoint(back, front) + cs * (front - back) * 0.5;
        let girth = 1.0.lerp(0.88, f);
        let plan = self.plan(z).lerp(1.0, f * f);
        let across = sn.signum() * sn.abs().powf(0.85.lerp(1.0, f)) * self.half_w * girth * plan;
        Vec3::new(
            self.center_x + across + self.toe_shift(z) * (1. - f),
            self.upper_y0.lerp(self.ankle_y, f),
            z,
        )
    }
}

/// Only the leather close to the heel bends with the foot. The shaft above
/// the ankle should follow the shin even on a tall riding boot.
fn calf_weight(rise: f32, scale: f32) -> f32 {
    0.45 + 0.55 * (rise / (0.055 * scale)).clamp(0., 1.)
}

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Gives vertices that share a position one normal, so the seam where a ring of the boot
/// closes on itself does not show as a crease.
fn weld_normals(positions: &[Vec3], normals: &mut [Vec3]) {
    let mut sums: std::collections::HashMap<[i32; 3], Vec3> = std::collections::HashMap::new();
    let key = |p: Vec3| (p * 20_000.0).round().as_ivec3().to_array();
    for (position, normal) in positions.iter().zip(normals.iter()) {
        *sums.entry(key(*position)).or_default() += *normal;
    }
    for (position, normal) in positions.iter().zip(normals.iter_mut()) {
        *normal = sums[&key(*position)].normalize_or(*normal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar_people::{BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character};

    #[test]
    fn a_boot_closes_on_the_same_ankle_ring_even_when_the_foot_turns() {
        let pack = build_synthetic_pack();
        let body = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("body");
        let profile = BodyProfile::build(
            &pack.mesh,
            &body.deformed_canonical_positions,
            &body.skeleton,
        );
        for pattern in [
            BootPattern::ankle(),
            BootPattern::field(),
            BootPattern::riding(),
        ] {
            let out = pattern.build(
                &profile,
                false,
                MaterialBinding::new("leather:boots", ashlar_people::PbrFallback::default()),
                None,
            );
            let upper = out
                .meshes
                .iter()
                .find(|m| m.name == "leather_boots")
                .expect("boots");
            let seam: Vec<_> = upper
                .uvs
                .iter()
                .enumerate()
                .filter_map(|(i, uv)| ((uv.y - 0.62).abs() < 1e-6).then_some(i))
                .collect();
            assert!(seam.len() >= 4 * 24);
            for &i in &seam {
                assert!(
                    seam.iter().any(|&j| i != j
                        && upper.uvs[i].distance(upper.uvs[j]) < 1e-6
                        && upper.positions[i].distance(upper.positions[j]) < 1e-6
                        && upper.joint_indices[i] == upper.joint_indices[j]
                        && upper.joint_weights[i]
                            .iter()
                            .zip(upper.joint_weights[j])
                            .all(|(a, b)| (a - b).abs() < 1e-6)),
                    "unmatched ankle vertex {i}"
                );
            }
        }
    }
}
