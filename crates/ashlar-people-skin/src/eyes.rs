//! Procedural 4-layer AA eye texture & nested sclera/iris + cornea mesh builder.

use std::f32::consts::{PI, TAU};

use ashlar_material::bake::{Dither, Planes};
use ashlar_people::{
    AppearanceSpec, BakedMesh, BodyRegion, BoneRole, CanonicalMesh, EyeAnchor, FittedSkeleton,
    MaterialBinding, PbrFallback, RuntimeMorphTarget, compute_mikktspace_tangents,
    compute_smooth_normals,
};
use glam::{Vec2, Vec3};

use crate::{
    image::{RgbaImage, make_planes},
    skin_tex::{hash2, linear_to_srgb_u8, value_noise_2d},
};

/// Iris radius in the eye texture's UV space: 11.7 mm across on a 24 mm eyeball.
///
/// The eyeball's UV is linear polar about the front of the eye: the radius from
/// `(0.5, 0.5)` is `0.495 * phi / PI`, where `phi` is the angle from the front.
pub const IRIS_RADIUS_UV: f32 = 0.082;

/// Pupil radius in the eye texture's UV space.
const PUPIL_RADIUS_UV: f32 = 0.026;

/// UV radius of the eyeball's rear pole.
const UV_REAR: f32 = 0.495;

/// Seamless periodic 2D value noise in `angle` (integer period `ang_period` around `TAU`)
/// and smooth along `radial`, eliminating the `atan2` `-π/+π` branch-cut seam.
#[inline]
#[allow(clippy::many_single_char_names)]
fn periodic_polar_noise(
    angle: f32,
    radial: f32,
    ang_period: i32,
    radial_freq: f32,
    seed: i32,
) -> f32 {
    let p = ang_period.max(1);
    let u = (angle / TAU).rem_euclid(1.0) * (p as f32);
    let v = radial * radial_freq;
    let ix = u.floor() as i32;
    let iy = v.floor() as i32;
    let fx = u - u.floor();
    let fy = v - v.floor();
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let x0 = ix.rem_euclid(p);
    let x1 = (ix + 1).rem_euclid(p);
    let a = hash2(x0 + seed * 31, iy + seed * 17);
    let b = hash2(x1 + seed * 31, iy + seed * 17);
    let c = hash2(x0 + seed * 31, iy + 1 + seed * 17);
    let d = hash2(x1 + seed * 31, iy + 1 + seed * 17);
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

/// Generate procedural `size × size` linear `f32` [`Planes`] for the eyeball
/// (radial-fiber iris, pupil, collarette ring, crypts, limbus border, veined sclera).
#[allow(clippy::many_single_char_names)]
#[must_use]
pub fn generate_eye_planes(appearance: &AppearanceSpec, size: u32) -> Planes {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut base_color = vec![[0.0_f32; 3]; total];
    let normal = vec![[0.0_f32, 0.0, 1.0]; total];
    let occlusion = vec![1.0_f32; total];
    let roughness = vec![0.05_f32; total];
    let metallic = vec![0.0_f32; total];

    let raw_e = Vec3::from_array(appearance.eye_color).clamp(Vec3::splat(0.03), Vec3::splat(0.90));
    let iris_base = Vec3::new(raw_e.x.powf(1.75), raw_e.y.powf(1.75), raw_e.z.powf(1.75))
        .clamp(Vec3::splat(0.02), Vec3::splat(0.45));
    let iris_inner = (iris_base * 1.5 + Vec3::new(0.08, 0.055, 0.015)).min(Vec3::splat(0.42));
    let limbus_col = iris_base * 0.14;

    let iris_r = IRIS_RADIUS_UV;
    let pupil_r = PUPIL_RADIUS_UV;
    let pupil_feather = 0.0045;

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            let du = u - 0.5;
            let dv = v - 0.5;
            let r = (du * du + dv * dv).sqrt();
            let angle = dv.atan2(du);

            let col = if r < pupil_r {
                let edge = ((r - (pupil_r - pupil_feather)) / pupil_feather).clamp(0.0, 1.0);
                Vec3::splat(0.003).lerp(iris_inner * 0.42, edge * edge)
            } else if r < iris_r {
                let t = (r - pupil_r) / (iris_r - pupil_r);
                let twist = angle + (periodic_polar_noise(angle, t, 44, 4.0, 1) - 0.5) * 0.08;
                let fiber_a = periodic_polar_noise(twist, t, 160, 5.0, 2);
                let fiber_b = periodic_polar_noise(twist, t, 384, 12.0, 3);
                let fiber_c = periodic_polar_noise(twist, t, 720, 18.0, 4);
                let radial_streaks =
                    (fiber_a * 0.45 + fiber_b * 0.35 + fiber_c * 0.20).clamp(0.0, 1.0);

                let collarette = (-((t - 0.24) / 0.14).powi(2)).exp();
                let ring_crest = (-((t - 0.34) / 0.06).powi(2)).exp() * (0.4 + 0.6 * fiber_b);
                let mut c =
                    iris_base.lerp(iris_inner, (collarette * 0.82 + ring_crest * 0.35).min(1.0));
                c *= 0.58 + 0.62 * radial_streaks;

                let crypt = periodic_polar_noise(angle, t, 96, 9.0, 5);
                if crypt < 0.34 {
                    c *= 0.60 + crypt;
                }
                let furrow =
                    ((t * 18.0 * PI).sin() * 0.5 + 0.5).powi(4) * f32::from(u8::from(t > 0.52));
                c *= 1.0 - furrow * 0.16;

                let limbus = ((t - 0.68) / 0.32).clamp(0.0, 1.0).powf(1.8);
                c.lerp(limbus_col, limbus * 0.92)
            } else {
                let t_sclera = ((r - iris_r) / 0.19).clamp(0.0, 1.0);
                let limbus_fade = (1.0 - ((r - iris_r) / 0.011).clamp(0.0, 1.0)).powi(2);
                let sclera_white = Vec3::new(0.58, 0.55, 0.52);
                let corner_pink = Vec3::new(0.54, 0.28, 0.27);
                let mut c = sclera_white.lerp(corner_pink, t_sclera * t_sclera * 0.58);

                let h_band = (du.abs() / (r + 1e-4)).powi(2);
                let vein_a = (periodic_polar_noise(angle, r, 100, 54.0, 7) - 0.5).abs();
                let vein_b = (periodic_polar_noise(angle, r, 214, 88.0, 9) - 0.5).abs();
                let vein = ((1.0 - (vein_a * 26.0).min(1.0)).powi(3) * 0.65
                    + (1.0 - (vein_b * 30.0).min(1.0)).powi(3) * 0.35)
                    * t_sclera
                    * (0.35 + 0.65 * h_band)
                    * 0.36;
                c = c.lerp(Vec3::new(0.48, 0.10, 0.09), vein);
                c.lerp(limbus_col * 1.15, limbus_fade * 0.54)
            };

            // The upper lid and lashes shade the top of the eyeball, the lower lid its foot.
            let lid_arch_y = 0.455 + (du * du) * 1.8;
            let upper_shadow = ((lid_arch_y - v) / 0.092).clamp(0.0, 1.0);
            let upper_ao = 1.0 - upper_shadow * upper_shadow * 0.72;
            let lower_shadow = ((v - (0.548 - du * du * 1.4)) / 0.08).clamp(0.0, 1.0);
            let lower_ao = 1.0 - lower_shadow * lower_shadow * 0.30;
            let col = col * upper_ao * lower_ao;

            base_color[py * w + px] = [
                col.x.clamp(0.0, 1.0),
                col.y.clamp(0.0, 1.0),
                col.z.clamp(0.0, 1.0),
            ];
        }
    }

    make_planes(
        size, 0.0, base_color, normal, occlusion, roughness, metallic, None,
    )
}

/// Generate a procedural `size × size` sRGB eye texture (radial-fiber iris,
/// pupil, collarette ring, crypts, dark limbus border, and veined sclera).
///
/// The front pole (`+Z`) maps to UV `(0.5, 0.5)`, with the iris occupying
/// radius `0..=`[`IRIS_RADIUS_UV`] and sclera occupying the outer region.
#[must_use]
pub fn generate_eye_texture(appearance: &AppearanceSpec, size: u32) -> RgbaImage {
    let planes = generate_eye_planes(appearance, size);
    let encoded = planes.encode(Dither::Ordered);
    RgbaImage {
        width: size,
        height: size,
        is_srgb: true,
        data: encoded.base_color.mips[0].clone(),
    }
}

/// Build the eyeball meshes using dedicated `EyeLeft` / `EyeRight` skeleton bones
/// when present (`HeroRig` or Blender glTF rigs), falling back to `eye.bone`.
#[must_use]
pub fn build_eye_meshes_for_skeleton(eyes: [EyeAnchor; 2], skeleton: &FittedSkeleton) -> BakedMesh {
    let left_bone = skeleton
        .find_role(&BoneRole::EyeLeft)
        .unwrap_or(eyes[0].bone);
    let right_bone = skeleton
        .find_role(&BoneRole::EyeRight)
        .unwrap_or(eyes[1].bone);
    let bones = [
        if eyes[0].center.x >= 0.0 {
            left_bone
        } else {
            right_bone
        },
        if eyes[1].center.x >= 0.0 {
            left_bone
        } else {
            right_bone
        },
    ];
    build_eye_meshes_with_bones(eyes, bones)
}

fn build_eye_meshes_with_bones(eyes: [EyeAnchor; 2], eye_bones: [u16; 2]) -> BakedMesh {
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();

    for (mut eye, bone) in eyes.into_iter().zip(eye_bones) {
        eye.bone = bone;
        append_eyeball_mesh(
            eye,
            &mut positions,
            &mut uvs,
            &mut indices,
            &mut joint_indices,
            &mut joint_weights,
        );
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);

    BakedMesh {
        name: "human_eyes".into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_targets: Vec::new(),
        material: MaterialBinding::new(
            "anatomy:eye",
            PbrFallback {
                base_color: [1.0, 1.0, 1.0, 1.0],
                metallic: 0.0,
                roughness: 0.05,
                ior: 1.336,
                clearcoat: 1.0,
                clearcoat_roughness: 0.02,
            },
        ),
        colors: Vec::new(),
    }
}

fn append_eyeball_mesh(
    eye: EyeAnchor,
    positions: &mut Vec<Vec3>,
    uvs: &mut Vec<Vec2>,
    indices: &mut Vec<u32>,
    joint_indices: &mut Vec<[u16; 4]>,
    joint_weights: &mut Vec<[f32; 4]>,
) {
    let rings = 16usize;
    let segs = 24usize;
    let base = positions.len() as u32;

    // Polar UV sphere aligned along +Z (phi=0 at front iris center, phi=PI at rear pole).
    for r in 0..=rings {
        let vf = (r as f32) / (rings as f32);
        let phi = vf * PI;
        let sin_p = phi.sin();
        let cos_p = phi.cos();
        let cornea_bulge = if cos_p > 0.78 {
            let t = (cos_p - 0.78) / 0.22;
            1.0 + 0.055 * t * t
        } else {
            1.0
        };
        let rad = eye.radius * 1.00 * cornea_bulge;
        // Linear polar: a UV distance is the same angle on the eye everywhere.
        let uv_r = (phi / PI) * UV_REAR;

        for s in 0..=segs {
            let theta = ((s as f32) / (segs as f32)) * TAU;
            let (st, ct) = theta.sin_cos();
            let dir = Vec3::new(sin_p * ct, sin_p * st, cos_p);
            positions.push(eye.center + dir * rad);
            uvs.push(Vec2::new(0.5 + ct * uv_r, 0.5 - st * uv_r));
            joint_indices.push([eye.bone, 0, 0, 0]);
            joint_weights.push([1.0, 0.0, 0.0, 0.0]);
        }
    }

    let stride = (segs + 1) as u32;
    for r in 0..rings {
        for s in 0..segs {
            let a = base + (r as u32) * stride + s as u32;
            let b = a + 1;
            let c = a + stride + 1;
            let d = a + stride;
            indices.extend_from_slice(&[a, d, c, a, c, b]);
        }
    }
}

/// Generate a feathered individual-lash RGBA texture (`v = 0` at eyelid root, `v = 1` at lash tips).
#[allow(clippy::many_single_char_names)]
pub fn generate_eyelash_texture(appearance: &AppearanceSpec, size: u32) -> RgbaImage {
    let w = size as usize;
    let h = size as usize;
    let mut data = vec![0u8; w * h * 4];
    let raw = Vec3::from_array(appearance.hair_color).clamp(Vec3::splat(0.02), Vec3::splat(0.95));
    // Eyelashes are naturally darker than scalp hair
    let lash_col = Vec3::new(raw.x.powf(2.4), raw.y.powf(2.4), raw.z.powf(2.4)) * 0.55;

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32); // 0 = root, 1 = tip
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            // Outer-edge envelope so lashes fade cleanly at inner/outer corners
            let edge_env = (u / 0.10).min(1.0) * ((1.0 - u) / 0.08).min(1.0);
            // Slight natural curved sweep along V
            let sweep = v * v * 0.035 * (u - 0.35);
            let us = (u + sweep).clamp(0.0, 1.0);

            // Multi-frequency clustered individual eyelash strands tapering cleanly toward tips
            let cluster = ((us * 36.0 * PI).sin().abs()).powf(1.8);
            let fine = ((us * 92.0 * PI + 0.7).sin().abs()).powf(2.2);
            let len_var = 0.62 + 0.38 * value_noise_2d(Vec2::new(us * 48.0, 1.7));
            // Longer lashes near the outer-middle (u ~ 0.65)
            let arch_len = (0.55 + 0.45 * (u * PI).sin().max(0.0).powf(0.75)) * len_var;

            let v_norm = (v / arch_len.max(0.15)).clamp(0.0, 1.0);
            let width_taper = (1.0 - v_norm).powf(0.75);
            let strand_density = (cluster * 0.62 + fine * 0.55) * width_taper;
            // Solid dark lash-line anchor at the very root (v < 0.14)
            let root_band = (1.0 - (v / 0.16).clamp(0.0, 1.0)).powi(2) * 0.85;
            let alpha = ((strand_density.max(root_band)) * edge_env * 1.45).clamp(0.0, 1.0);

            let tip_lift = 0.75 + 0.35 * v;
            let col = lash_col * tip_lift;
            let out_i = (py * w + px) * 4;
            data[out_i] = linear_to_srgb_u8(col.x);
            data[out_i + 1] = linear_to_srgb_u8(col.y);
            data[out_i + 2] = linear_to_srgb_u8(col.z);
            data[out_i + 3] = (alpha * 255.0).round() as u8;
        }
    }

    RgbaImage {
        width: size,
        height: size,
        is_srgb: true,
        data,
    }
}

/// Fit lashes to the evaluated skin in bind pose. Roots follow the upper and lower
/// lids and inherit their blink deltas wherever the mesh supplies those morphs.
pub fn build_fitted_eyelashes(
    eyes: [EyeAnchor; 2],
    appearance: &AppearanceSpec,
    skin: &BakedMesh,
) -> BakedMesh {
    eyelash_strips(eyes, appearance, Some(skin))
}

#[allow(clippy::too_many_lines, clippy::similar_names)]
fn eyelash_strips(
    eyes: [EyeAnchor; 2],
    appearance: &AppearanceSpec,
    skin: Option<&BakedMesh>,
) -> BakedMesh {
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();
    let mut blink_l_pos = Vec::new();
    let mut blink_r_pos = Vec::new();

    let segs_u = 14usize;
    let segs_v = 3usize;

    for eye in &eyes {
        let lid = skin.map(|mesh| crate::lids::EyelidSurface::new(*eye, mesh));
        let is_left = eye.center.x >= 0.0;
        let side = if is_left { 1.0_f32 } else { -1.0_f32 };
        let base_v = positions.len() as u32;
        let r_root = eye.radius * 1.24;

        for iu in 0..=segs_u {
            let u = (iu as f32) / (segs_u as f32); // 0 = inner corner, 1 = outer corner
            let arch = (u * PI).sin().max(0.0).powf(0.80);
            // Span cleanly across the relaxed upper eyelid opening
            let az = (-0.54 + u * 1.12) * side;
            let el_open = 0.00 + 0.23 * arch;
            let el_closed = -0.18 + 0.04 * arch;

            let dir_open = Vec3::new(
                el_open.cos() * az.sin(),
                el_open.sin(),
                el_open.cos() * az.cos(),
            );
            let dir_closed = Vec3::new(
                el_closed.cos() * az.sin(),
                el_closed.sin(),
                el_closed.cos() * az.cos(),
            );

            let root_open = eye.center + dir_open * r_root;
            let root_closed = eye.center + dir_closed * r_root;

            let delta = root_closed - root_open;
            let (root_open, blink) = lid
                .as_ref()
                .map_or((root_open, delta), |fit| fit.fit(root_open, true, delta));
            let root_closed = root_open + blink;

            // Delicate natural upper lash curl sweeping forward & upward (longest near outer-mid)
            let lash_len = eye.radius * (0.44 + 0.36 * (u * 0.85 + 0.15).min(1.0) * arch);

            for iv in 0..=segs_v {
                let v = (iv as f32) / (segs_v as f32);
                let out_open = Vec3::new(
                    side * (0.16 + 0.24 * u) * v,
                    0.12 * v + 0.42 * v * v,
                    0.90 * v,
                ) * lash_len;
                let out_closed = Vec3::new(
                    side * (0.12 + 0.18 * u) * v,
                    -0.42 * v - 0.12 * v * v,
                    0.85 * v,
                ) * lash_len;

                let p_open = root_open + out_open;
                let p_closed = root_closed + out_closed;
                let delta = p_closed - p_open;

                positions.push(p_open);
                uvs.push(Vec2::new(u, v));
                joint_indices.push([eye.bone, 0, 0, 0]);
                joint_weights.push([1.0, 0.0, 0.0, 0.0]);
                if is_left {
                    blink_l_pos.push(delta);
                    blink_r_pos.push(Vec3::ZERO);
                } else {
                    blink_l_pos.push(Vec3::ZERO);
                    blink_r_pos.push(delta);
                }
            }
        }

        let stride = (segs_v + 1) as u32;
        for iu in 0..segs_u {
            for iv in 0..segs_v {
                let a = base_v + (iu as u32) * stride + iv as u32;
                let b = a + 1;
                let c = a + stride + 1;
                let d = a + stride;
                if is_left {
                    indices.extend_from_slice(&[a, d, c, a, c, b]);
                } else {
                    indices.extend_from_slice(&[a, c, d, a, b, c]);
                }
            }
        }

        // Delicate shorter lower eyelashes curving gently outward & downward along lower lid rim
        let lo_base = positions.len() as u32;
        let lo_r = eye.radius * 1.22;
        for iu in 0..=segs_u {
            let u = (iu as f32) / (segs_u as f32);
            let arch = (u * PI).sin().max(0.0).powf(0.90);
            let az = (-0.46 + u * 0.98) * side;
            let el = -0.05 - 0.19 * arch;
            let dir = Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos());
            let root = eye.center + dir * lo_r;
            let (root, delta) = lid
                .as_ref()
                .map_or((root, Vec3::ZERO), |fit| fit.fit(root, false, Vec3::ZERO));
            let lo_len = eye.radius * (0.14 + 0.12 * arch);
            for iv in 0..=segs_v {
                let v = (iv as f32) / (segs_v as f32);
                let out = Vec3::new(
                    side * (0.10 + 0.16 * u) * v,
                    -0.35 * v - 0.18 * v * v,
                    0.88 * v,
                ) * lo_len;
                positions.push(root + out);
                // Map lower lashes to sparser upper V half of lash texture (0.35..1.0) so they look subtle & fine!
                uvs.push(Vec2::new(u, 0.30 + 0.70 * v));
                joint_indices.push([eye.bone, 0, 0, 0]);
                joint_weights.push([1.0, 0.0, 0.0, 0.0]);
                blink_l_pos.push(if is_left { delta } else { Vec3::ZERO });
                blink_r_pos.push(if is_left { Vec3::ZERO } else { delta });
            }
        }
        for iu in 0..segs_u {
            for iv in 0..segs_v {
                let a = lo_base + (iu as u32) * stride + iv as u32;
                let b = a + 1;
                let c = a + stride + 1;
                let d = a + stride;
                if is_left {
                    indices.extend_from_slice(&[a, c, d, a, b, c]);
                } else {
                    indices.extend_from_slice(&[a, d, c, a, c, b]);
                }
            }
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    let zero_n = vec![Vec3::ZERO; positions.len()];
    let raw = Vec3::from_array(appearance.hair_color).clamp(Vec3::splat(0.02), Vec3::splat(0.95));

    BakedMesh {
        name: "human_eyelashes".into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_targets: vec![
            RuntimeMorphTarget {
                name: "eyeBlinkLeft".into(),
                position_deltas: blink_l_pos,
                normal_deltas: zero_n.clone(),
            },
            RuntimeMorphTarget {
                name: "eyeBlinkRight".into(),
                position_deltas: blink_r_pos,
                normal_deltas: zero_n,
            },
        ],
        material: MaterialBinding::new(
            "anatomy:eyelashes",
            PbrFallback {
                base_color: [raw.x * 0.4, raw.y * 0.4, raw.z * 0.4, 1.0],
                metallic: 0.0,
                roughness: 0.55,
                ior: 1.55,
                clearcoat: 0.0,
                clearcoat_roughness: 0.5,
            },
        ),
        colors: Vec::new(),
    }
}

/// Build glossy wet lower-eyelid tear meniscus ridges + warm pink lacrimal
/// caruncle corners for both eyes, adding that unmistakable living moisture gleam
/// where the lower eyelid meets the eyeball.
#[allow(clippy::too_many_lines, clippy::similar_names)]
pub fn build_tear_meniscus_meshes(eyes: [EyeAnchor; 2]) -> BakedMesh {
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();

    for eye in eyes {
        let is_left = eye.center.x >= 0.0;
        let side = if is_left { 1.0_f32 } else { -1.0_f32 };

        // 1. Curved wet lower-lid tear meniscus strip sitting flush against lower sclera
        let segs_u = 16usize;
        let segs_v = 4usize;
        let base_v = positions.len() as u32;
        let r_eye = eye.radius * 1.06;

        for iu in 0..=segs_u {
            let u = (iu as f32) / (segs_u as f32);
            let arch = (u * PI).sin();
            let az = (-0.50 + u * 1.02) * side;
            let el_center = -0.04 - 0.19 * arch;
            let tube_r = eye.radius * (0.025 + 0.032 * arch);

            let dir = Vec3::new(
                el_center.cos() * az.sin(),
                el_center.sin(),
                el_center.cos() * az.cos(),
            );
            let spine = eye.center + dir * r_eye;

            for iv in 0..=segs_v {
                let v = (iv as f32) / (segs_v as f32);
                let ang = (v - 0.5) * PI;
                let off = dir * (ang.cos() * tube_r) + Vec3::Y * (ang.sin() * tube_r);
                positions.push(spine + off);
                uvs.push(Vec2::new(u, v));
                joint_indices.push([eye.bone, 0, 0, 0]);
                joint_weights.push([1.0, 0.0, 0.0, 0.0]);
            }
        }
        let stride = (segs_v + 1) as u32;
        for iu in 0..segs_u {
            for iv in 0..segs_v {
                let a = base_v + (iu as u32) * stride + iv as u32;
                let b = a + 1;
                let c = a + stride + 1;
                let d = a + stride;
                if is_left {
                    indices.extend_from_slice(&[a, b, c, a, c, d]);
                } else {
                    indices.extend_from_slice(&[a, c, b, a, d, c]);
                }
            }
        }

        // 2. Subtle glossy pink lacrimal caruncle tucked naturally inside the inner medial canthus
        let car_az = -0.58 * side;
        let car_el = -0.05_f32;
        let car_dir = Vec3::new(
            car_el.cos() * car_az.sin(),
            car_el.sin(),
            car_el.cos() * car_az.cos(),
        );
        let car_center = eye.center + car_dir * (eye.radius * 1.02);
        let rx = eye.radius * 0.085;
        let ry = eye.radius * 0.065;
        let rz = eye.radius * 0.06;
        let c_base = positions.len() as u32;
        let c_rings = 6usize;
        let c_segs = 8usize;
        for r in 0..=c_rings {
            let phi = ((r as f32) / (c_rings as f32)) * PI;
            for s in 0..=c_segs {
                let theta = ((s as f32) / (c_segs as f32)) * TAU;
                let d = Vec3::new(
                    phi.sin() * theta.cos() * rx,
                    phi.cos() * ry,
                    phi.sin() * theta.sin() * rz,
                );
                positions.push(car_center + d);
                uvs.push(Vec2::new(
                    (s as f32) / (c_segs as f32),
                    (r as f32) / (c_rings as f32),
                ));
                joint_indices.push([eye.bone, 0, 0, 0]);
                joint_weights.push([1.0, 0.0, 0.0, 0.0]);
            }
        }
        let c_stride = (c_segs + 1) as u32;
        for r in 0..c_rings {
            for s in 0..c_segs {
                let a = c_base + (r as u32) * c_stride + s as u32;
                let b = a + 1;
                let c = a + c_stride + 1;
                let d = a + c_stride;
                indices.extend_from_slice(&[a, c, d, a, b, c]);
            }
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);

    BakedMesh {
        name: "human_tear_meniscus".into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_targets: Vec::new(),
        material: MaterialBinding::new(
            "anatomy:tear_meniscus",
            PbrFallback {
                base_color: [0.58, 0.24, 0.25, 0.72],
                metallic: 0.0,
                roughness: 0.03,
                ior: 1.336,
                clearcoat: 1.0,
                clearcoat_roughness: 0.015,
            },
        ),
        colors: Vec::new(),
    }
}

/// Synthesize a directional individual-hair eyebrow texture (`u = 0` medial head,
/// `u = 1` lateral tail; `v = 0` lower edge, `v = 1` upper edge) with soft hair-by-hair
/// feathered alpha and realistic angled growth flow.
#[allow(clippy::many_single_char_names)]
pub fn generate_eyebrow_texture(appearance: &AppearanceSpec, size: u32) -> RgbaImage {
    let w = size as usize;
    let h = (size / 2).max(64) as usize;
    let mut data = vec![0u8; w * h * 4];
    let raw = Vec3::from_array(appearance.hair_color).clamp(Vec3::splat(0.02), Vec3::splat(0.95));
    // Natural biological brow pigment (never harsh solid black)
    let brow_col = Vec3::new(raw.x.powf(2.1), raw.y.powf(2.1), raw.z.powf(2.1)) * 0.92;

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32); // 0 = bottom brow rim, 1 = top brow rim
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32); // 0 = inner glabella, 1 = outer tail

            // Delicate natural eyebrow silhouette (soft feathered inner head, sleek tapered tail)
            let arch_center = 0.48 + 0.10 * (u * PI * 1.12).sin() - 0.10 * u * u;
            let half_thick = 0.36
                * (1.0 - 0.62 * u * u)
                * (u / 0.18).min(1.0).powf(0.55)
                * ((1.0 - u) / 0.24).min(1.0).powf(0.65);
            let dv = ((v - arch_center) / half_thick.max(0.035)).abs();
            let env = (1.0 - dv * dv).clamp(0.0, 1.0).powf(1.15);

            // Fine crisp directional brow hairs (skin peeks naturally between strands!)
            let angle = (0.40 + u * 1.00).min(1.38);
            let (sa, ca) = angle.sin_cos();
            let p_along = u * sa + v * ca;
            let p_across = u * ca - v * sa;

            let s1 = value_noise_2d(Vec2::new(p_across * 165.0, p_along * 18.0));
            let s2 = value_noise_2d(Vec2::new(p_across * 340.0 + 5.7, p_along * 32.0));
            let hair = (s1 * 0.52 + s2 * 0.48).clamp(0.0, 1.0);
            let strand_spike = ((hair - 0.18) / 0.46).clamp(0.0, 1.0);

            // Soft feathered inner head & natural skin-through-hair translucency
            let medial_fade = 0.52 + 0.48 * (u / 0.26).min(1.0);
            let alpha = (strand_spike * env * medial_fade * 1.3).clamp(0.0, 0.92);

            let tone = 0.58 + 0.72 * hair;
            let col = brow_col * tone;
            let idx = (py * w + px) * 4;
            data[idx] = linear_to_srgb_u8(col.x);
            data[idx + 1] = linear_to_srgb_u8(col.y);
            data[idx + 2] = linear_to_srgb_u8(col.z);
            data[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }

    RgbaImage {
        width: size,
        height: h as u32,
        is_srgb: true,
        data,
    }
}

/// Build 2-layer eyebrow meshes and transfer facial brow morph targets from `body_mesh`
/// when supplied, so eyebrows move in sync with `browDown*`, `browInnerUp`, and `browOuterUp*`.
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::many_single_char_names
)]
#[must_use]
pub fn build_eyebrow_meshes_with_morphs(
    canonical: &CanonicalMesh,
    deformed_positions: &[Vec3],
    skeleton: &FittedSkeleton,
    appearance: &AppearanceSpec,
    sex: f32,
    seed: u64,
    body_mesh: Option<&BakedMesh>,
) -> BakedMesh {
    let head_bone = skeleton.find_any_bone(&["head", "neck_01"]).unwrap_or(0);

    // Measure canonical vertical landmark coordinates
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for q in &canonical.quads {
        for &vi in q {
            let y = canonical.positions[vi as usize].y;
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    let height_span = (max_y - min_y).max(0.1);
    let head_scale = height_span / 1.6659;
    let eye_y = min_y + 0.9275 * height_span;
    let brow_y = eye_y + 0.0178 * head_scale;

    // Collect deformed face triangles & normals around the brow zone for exact surface snapping
    let mut body_tris = Vec::with_capacity(canonical.quads.len() * 6);
    for q in &canonical.quads {
        body_tris.extend_from_slice(&[q[0], q[1], q[2]]);
        if q[2] != q[3] {
            body_tris.extend_from_slice(&[q[0], q[2], q[3]]);
        }
    }
    let def_normals = compute_smooth_normals(deformed_positions, &body_tris);

    let mut brow_tris: Vec<[usize; 3]> = Vec::new();
    for (&q, &r) in canonical.quads.iter().zip(&canonical.face_regions) {
        if r != BodyRegion::Face {
            continue;
        }
        let c = canonical.positions[q[0] as usize];
        if c.z > 0.06 * head_scale
            && c.y > eye_y + 0.002 * head_scale
            && c.y < brow_y + 0.028 * head_scale
            && c.x.abs() < 0.078 * head_scale
        {
            brow_tris.push([q[0] as usize, q[1] as usize, q[2] as usize]);
            if q[2] != q[3] {
                brow_tris.push([q[0] as usize, q[2] as usize, q[3] as usize]);
            }
        }
    }

    // Exact barycentric snap in canonical (x, y) onto the deformed brow ridge triangles
    // (never sinks inside convex forehead skin!).
    let project_brow = |cx: f32, cy: f32| -> (Vec3, Vec3) {
        let mut best_p = Vec3::new(cx, cy, 0.14 * head_scale);
        let mut best_n = Vec3::Z;
        let mut best_d2 = f32::INFINITY;
        for &[i0, i1, i2] in &brow_tris {
            let a = canonical.positions[i0];
            let b = canonical.positions[i1];
            let c = canonical.positions[i2];
            let v0 = Vec2::new(b.x - a.x, b.y - a.y);
            let v1 = Vec2::new(c.x - a.x, c.y - a.y);
            let v2 = Vec2::new(cx - a.x, cy - a.y);
            let det = v0.x * v1.y - v0.y * v1.x;
            if det.abs() > 1e-10 {
                let u = (v2.x * v1.y - v2.y * v1.x) / det;
                let v = (v0.x * v2.y - v0.y * v2.x) / det;
                let w = 1.0 - u - v;
                if u >= -0.02 && v >= -0.02 && w >= -0.02 {
                    let dp = deformed_positions[i0] * w
                        + deformed_positions[i1] * u
                        + deformed_positions[i2] * v;
                    let dn = (def_normals[i0] * w + def_normals[i1] * u + def_normals[i2] * v)
                        .normalize_or(Vec3::Z);
                    return (dp, dn);
                }
            }
            let mid = (a + b + c) / 3.0;
            let d2 = (mid.x - cx).powi(2) + (mid.y - cy).powi(2);
            if d2 < best_d2 {
                best_d2 = d2;
                best_p = (deformed_positions[i0] + deformed_positions[i1] + deformed_positions[i2])
                    / 3.0;
                best_n =
                    (def_normals[i0] + def_normals[i1] + def_normals[i2]).normalize_or(Vec3::Z);
            }
        }
        (best_p, best_n)
    };

    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();

    // Sex-adaptive brow arch & fullness: natural composed anatomical proportions (never caterpillars!)
    let fem = sex.clamp(-1.0, 1.0) * 0.5 + 0.5;
    let arch_lift = (0.0014 + 0.0018 * fem) * head_scale;
    let brow_h = (0.0118 - 0.0034 * fem) * head_scale;
    let y_shift = (-0.0014 + 0.0009 * fem) * head_scale;
    let seed_jit = (((seed & 0xFF) as f32) / 255.0 - 0.5) * 0.0005 * head_scale;

    let segs_u = 16usize;
    let segs_v = 4usize;

    for &side in &[-1.0_f32, 1.0_f32] {
        // 2 snug delicate layers (+0.8mm base + +1.3mm subtle outer sheen) hugging brow bone tightly!
        for &(layer_lift, layer_y_off) in &[(0.0016_f32, 0.0_f32), (0.0024_f32, 0.0003_f32)] {
            let base_v = positions.len() as u32;
            for iu in 0..=segs_u {
                let u = (iu as f32) / (segs_u as f32); // 0 = inner medial brow, 1 = outer tail
                let cx = side * (0.0110 + u * 0.0435) * head_scale;
                let arch_curve = brow_y
                    + y_shift
                    + seed_jit
                    + layer_y_off * head_scale
                    + arch_lift * (u * PI * 1.06).sin()
                    - 0.0018 * head_scale * u * u;
                for iv in 0..=segs_v {
                    let v = (iv as f32) / (segs_v as f32);
                    let cy = arch_curve + (v - 0.5) * brow_h;
                    let (p_surf, n_surf) = project_brow(cx, cy);
                    let pillow = (v * PI).sin() * (u * PI).sin() * 0.0005 * head_scale;
                    positions.push(p_surf + n_surf * (layer_lift * head_scale + pillow));
                    uvs.push(Vec2::new(u, v));
                    joint_indices.push([head_bone, 0, 0, 0]);
                    joint_weights.push([1.0, 0.0, 0.0, 0.0]);
                }
            }
            let stride = (segs_v + 1) as u32;
            for iu in 0..segs_u {
                for iv in 0..segs_v {
                    let a = base_v + (iu as u32) * stride + iv as u32;
                    let b = a + 1;
                    let c = a + stride + 1;
                    let d = a + stride;
                    if side > 0.0 {
                        indices.extend_from_slice(&[a, d, c, a, c, b]);
                    } else {
                        indices.extend_from_slice(&[a, c, d, a, b, c]);
                    }
                }
            }
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    let raw = Vec3::from_array(appearance.hair_color).clamp(Vec3::splat(0.02), Vec3::splat(0.95));

    let morph_targets = body_mesh
        .map(|body| {
            transfer_nearest_morphs(
                &positions,
                body,
                &[
                    "browDownLeft",
                    "browDownRight",
                    "browInnerUp",
                    "browOuterUpLeft",
                    "browOuterUpRight",
                    "eyeSquintLeft",
                    "eyeSquintRight",
                ],
                0.025 * head_scale,
            )
        })
        .unwrap_or_default();

    BakedMesh {
        name: "human_eyebrows".into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_targets,
        material: MaterialBinding::new(
            "hair:eyebrows",
            PbrFallback {
                base_color: [raw.x * 0.65, raw.y * 0.65, raw.z * 0.65, 1.0],
                metallic: 0.0,
                roughness: 0.62,
                ior: 1.55,
                clearcoat: 0.0,
                clearcoat_roughness: 0.5,
            },
        ),
        colors: Vec::new(),
    }
}

/// Transfer named [`RuntimeMorphTarget`] deltas from `body_mesh` onto an overlaid facial
/// mesh (eyebrows or beard) by matching each target vertex to its nearest body vertex
/// within `max_dist`.
pub(crate) fn transfer_nearest_morphs(
    positions: &[Vec3],
    body_mesh: &BakedMesh,
    target_names: &[&str],
    max_dist: f32,
) -> Vec<RuntimeMorphTarget> {
    if positions.is_empty() || body_mesh.positions.is_empty() || body_mesh.morph_targets.is_empty()
    {
        return Vec::new();
    }
    let matching: Vec<&RuntimeMorphTarget> = body_mesh
        .morph_targets
        .iter()
        .filter(|mt| target_names.contains(&mt.name.as_str()))
        .collect();
    if matching.is_empty() {
        return Vec::new();
    }
    // Bounding box of target mesh + margin to filter body vertices quickly.
    let mut bmin = Vec3::splat(f32::INFINITY);
    let mut bmax = Vec3::splat(f32::NEG_INFINITY);
    for &p in positions {
        bmin = bmin.min(p);
        bmax = bmax.max(p);
    }
    let pad = Vec3::splat(max_dist.max(0.015));
    let lo = bmin - pad;
    let hi = bmax + pad;
    let candidates: Vec<(usize, Vec3)> = body_mesh
        .positions
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y && p.z >= lo.z && p.z <= hi.z
        })
        .map(|(i, &p)| (i, p))
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let max_d2 = max_dist * max_dist;
    let nearest: Vec<Option<usize>> = positions
        .iter()
        .map(|&p| {
            let mut best_idx = None;
            let mut best_d2 = max_d2;
            for &(bi, bp) in &candidates {
                let d2 = p.distance_squared(bp);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_idx = Some(bi);
                }
            }
            best_idx
        })
        .collect();

    let zero_n = vec![Vec3::ZERO; positions.len()];
    let mut out = Vec::with_capacity(matching.len());
    for mt in matching {
        let mut pos_deltas = vec![Vec3::ZERO; positions.len()];
        let mut any = false;
        for (vi, &src) in nearest.iter().enumerate() {
            if let Some(bi) = src
                && let Some(&d) = mt.position_deltas.get(bi)
                && d.length_squared() > 1e-10
            {
                pos_deltas[vi] = d;
                any = true;
            }
        }
        if any {
            out.push(RuntimeMorphTarget {
                name: mt.name.clone(),
                position_deltas: pos_deltas,
                normal_deltas: zero_n.clone(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The angle from the front of the eye at which the eyeball's UV reaches `uv_radius`,
    /// read off the mesh's own vertices along one meridian.
    fn angle_at_uv_radius(mesh: &BakedMesh, center: Vec3, uv_radius: f32) -> f32 {
        let mut samples: Vec<(f32, f32)> = mesh
            .positions
            .iter()
            .zip(&mesh.uvs)
            .filter(|(p, _)| (**p - center).x.abs() < 1e-6 && (**p - center).y >= 0.0)
            .map(|(p, uv)| {
                let d = (*p - center).normalize();
                (uv.distance(Vec2::splat(0.5)), d.z.clamp(-1.0, 1.0).acos())
            })
            .collect();
        samples.sort_by(|a, b| a.0.total_cmp(&b.0));
        samples.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-6);
        let k = samples
            .windows(2)
            .position(|w| w[0].0 <= uv_radius && uv_radius <= w[1].0)
            .expect("radius inside the mesh");
        let ((r0, a0), (r1, a1)) = (samples[k], samples[k + 1]);
        a0 + (a1 - a0) * (uv_radius - r0) / (r1 - r0)
    }

    /// At 8da77b5 the eyeball's UV was linear polar to 0.495 at the rear pole, with the
    /// pupil at 0.026 and the iris at 0.082: 9.45 and 29.8 degrees from the front.
    #[test]
    fn the_pupil_and_iris_cover_the_angles_they_did() {
        let center = Vec3::new(0.03, 1.6, 0.1);
        let eye = EyeAnchor {
            center,
            radius: 0.012,
            bone: 0,
        };
        let mesh = build_eye_meshes_with_bones([eye, eye], [0, 0]);
        let pupil = angle_at_uv_radius(&mesh, center, PUPIL_RADIUS_UV).to_degrees();
        let iris = angle_at_uv_radius(&mesh, center, IRIS_RADIUS_UV).to_degrees();
        assert!(
            (pupil - 0.026 / 0.495 * 180.0).abs() < 0.05,
            "pupil at {pupil} degrees"
        );
        assert!(
            (iris - 0.082 / 0.495 * 180.0).abs() < 0.05,
            "iris at {iris} degrees"
        );

        // The texture draws them there: a black pupil, a coloured iris, a white sclera.
        let planes = generate_eye_planes(&AppearanceSpec::default(), 512);
        let at = |r: f32| {
            let x = ((0.5 + r) * 512.0) as usize;
            let [red, green, blue] = planes.base_color[256 * 512 + x];
            (red + green + blue) / 3.0
        };
        assert!(at(0.015) < 0.01, "pupil {}", at(0.015));
        assert!(at(0.05) > 0.02, "iris {}", at(0.05));
        assert!(
            at(0.12) > at(0.06) * 2.0,
            "sclera {} against iris {}",
            at(0.12),
            at(0.06)
        );
    }
}
