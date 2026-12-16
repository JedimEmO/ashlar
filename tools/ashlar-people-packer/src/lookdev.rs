//! Fast pure-Rust shadow-mapped headless portrait renderer for visual look-dev verification.
//!
//! Rasterizes the actual `BakedMesh`es (`human_body`, `human_eyes`, `human_tear_meniscus`,
//! `human_eyelashes`, `human_eyebrows`, `human_hair`, `human_hair_cards`, `human_beard`,
//! `human_beard_cards`, garments) with a real `1024×1024` 3×3-PCF key-light shadow map,
//! bilinear texture filtering, Penner SSS LUT, Kajiya-Kay hair sheen, wet eye catchlights,
//! and 2-pass soft alpha compositing so our offline verification matches real-time lighting.

use std::path::Path;

use anyhow::{Result, ensure};
use ashlar_people::{BakedMesh, BodyPack, CharacterSpec, FittedSkeleton, LodLevel};
use ashlar_people_skin::{
    CanonicalSkinCache, HairStyle, MaterialSynthCatalog, PbrTextureSet, PortraitMeshes, RgbaImage,
    generate_beard_card_atlas, generate_beard_texture, generate_eye_texture,
    generate_eyebrow_texture, generate_eyelash_texture, generate_hair_card_atlas,
    generate_hair_textures, generate_skin_textures_cached,
};
use ashlar_people_wardrobe::{
    ClothSimState, EquipmentLoadout, EquippedCharacter, OutfitPreset, WardrobeSpec,
    assemble_wardrobe, posed_cloth_capsules, rest_cloth_capsules, rest_pose_capsules,
};
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};

/// Local Penner pre-integrated SSS LUT used only by the offline CPU lookdev renderer.
fn build_cpu_sss_lut(size: u32) -> RgbaImage {
    const SKIN_GAUSSIANS: [(f32, [f32; 3]); 6] = [
        (0.0064, [0.233, 0.455, 0.649]),
        (0.0484, [0.100, 0.336, 0.344]),
        (0.1870, [0.118, 0.198, 0.000]),
        (0.5670, [0.113, 0.007, 0.007]),
        (1.9900, [0.358, 0.004, 0.000]),
        (7.4100, [0.078, 0.000, 0.000]),
    ];
    let mut data = vec![0u8; (size * size * 4) as usize];
    let steps = 48_i32;
    let inv_size = 1.0 / (size.max(2) - 1) as f32;
    for y in 0..size {
        let v = (y as f32) * inv_size;
        let radius_mm = 1.0 / (0.005 + v * 0.16);
        for x in 0..size {
            let u = (x as f32) * inv_size;
            let theta = (u * 2.0 - 1.0).clamp(-1.0, 1.0).acos();
            let mut num = [0.0_f32; 3];
            let mut den = [0.0_f32; 3];
            for s in -steps..=steps {
                let phi = (s as f32 / steps as f32) * std::f32::consts::FRAC_PI_2;
                let dist_mm = 2.0 * radius_mm * (phi * 0.5).abs().sin();
                let r2 = dist_mm * dist_mm;
                let mut profile = [0.0_f32; 3];
                for &(var, weight) in &SKIN_GAUSSIANS {
                    let g = (-r2 / (2.0 * var)).exp() / (2.0 * std::f32::consts::PI * var).sqrt();
                    profile[0] += weight[0] * g;
                    profile[1] += weight[1] * g;
                    profile[2] += weight[2] * g;
                }
                let n_dot_l = (theta + phi).cos().max(0.0);
                for c in 0..3 {
                    num[c] += profile[c] * n_dot_l;
                    den[c] += profile[c];
                }
            }
            let idx = ((y * size + x) * 4) as usize;
            for c in 0..3 {
                let val = if den[c] > 1e-8 {
                    (num[c] / den[c]).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                data[idx + c] = (val * 255.0).round() as u8;
            }
            data[idx + 3] = 255;
        }
    }
    RgbaImage {
        width: size,
        height: size,
        is_srgb: false,
        data,
    }
}

/// Camera framing preset for headless look-dev renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum LookdevFraming {
    /// Tight head-and-shoulders portrait (hair/face fidelity).
    Portrait,
    /// Upper-body 3/4 bust (collar, cuirass, pauldrons, cloak yoke).
    Bust,
    /// Full-body studio shot (boots to crown, full simulated cloak & skirt drape).
    FullBody,
}

/// Skeletal pose applied before cloth settling & rendering (matches `ashlar-people-bevy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum LookdevPose {
    /// Canonical bind A-pose.
    Bind,
    /// Natural standing hero idle (relaxed arms down at sides, matching `people-studio` startup!).
    Idle,
    /// Mid-stride walk pose (opposite arms & legs swinging, testing dynamic cloth collision!).
    WalkStride,
    /// Raise the left arm and bend the elbow to inspect shoulder and sleeve clearance.
    Reach,
    /// Lift the left upper arm above shoulder height for overhead clearance checks.
    HighReach,
}

#[allow(clippy::struct_excessive_bools)]
struct DrawSurface<'a> {
    mesh: &'a BakedMesh,
    albedo: Option<&'a RgbaImage>,
    normal: Option<&'a RgbaImage>,
    orm: Option<&'a RgbaImage>,
    flat_color: Vec3,
    flat_alpha: f32,
    roughness: f32,
    metallic: f32,
    sheen: f32,
    alpha_blend: bool,
    cast_shadow: bool,
    double_sided: bool,
    repeat_u: bool,
    repeat_v: bool,
    is_skin: bool,
    is_eye: bool,
    is_hair: bool,
}

#[derive(Clone, Copy)]
struct AlphaSample {
    z: f32,
    rgb: Vec3,
    a: f32,
}

/// Render the standard portrait preset to a PNG.
pub fn render_lookdev_portrait(
    pack: &BodyPack,
    skin_cache: &CanonicalSkinCache,
    spec: &CharacterSpec,
    hair_style: HairStyle,
    yaw_rad: f32,
    out_path: &Path,
) -> Result<()> {
    let wardrobe = OutfitPreset::Commoner.build();
    render_lookdev_wardrobe(
        pack,
        skin_cache,
        spec,
        &wardrobe,
        hair_style,
        LookdevFraming::Portrait,
        LookdevPose::Bind,
        yaw_rad,
        Vec3::new(0.4, 0.0, -1.0),
        out_path,
    )
}

fn eval_pose_skin_matrices(skeleton: &FittedSkeleton, pose: LookdevPose) -> Vec<Mat4> {
    let n = skeleton.bones.len();
    if pose == LookdevPose::Bind {
        return vec![Mat4::IDENTITY; n];
    }
    let mut model = vec![Mat4::IDENTITY; n];
    let mut skin = vec![Mat4::IDENTITY; n];
    for (i, bone) in skeleton.bones.iter().enumerate() {
        let rot = match pose {
            LookdevPose::Bind => Quat::IDENTITY,
            LookdevPose::Idle => match bone.name.as_str() {
                "upperarm_r" => Quat::from_rotation_z(0.28) * Quat::from_rotation_x(-0.06),
                "upperarm_l" => Quat::from_rotation_z(-0.28) * Quat::from_rotation_x(-0.06),
                "lowerarm_r" | "lowerarm_l" | "forearm_r" | "forearm_l" => {
                    Quat::from_rotation_x(-0.14)
                }
                _ => Quat::IDENTITY,
            },
            LookdevPose::Reach => match bone.name.as_str() {
                "clavicle_l" => Quat::from_rotation_z(0.15),
                "upperarm_l" => Quat::from_rotation_z(0.85),
                "lowerarm_l" | "forearm_l" => Quat::from_rotation_x(-0.8),
                _ => Quat::IDENTITY,
            },
            LookdevPose::HighReach => match bone.name.as_str() {
                "clavicle_l" => Quat::from_rotation_z(0.32),
                "upperarm_l" => Quat::from_rotation_z(1.48),
                "lowerarm_l" | "forearm_l" => Quat::from_rotation_x(-0.46),
                _ => Quat::IDENTITY,
            },
            LookdevPose::WalkStride => match bone.name.as_str() {
                "spine_01" => Quat::from_rotation_y(0.05),
                "spine_03" | "chest" => Quat::from_rotation_y(-0.07),
                "upperarm_r" => Quat::from_rotation_z(0.28) * Quat::from_rotation_x(0.20),
                "lowerarm_r" | "forearm_r" => Quat::from_rotation_x(-0.36),
                "upperarm_l" => Quat::from_rotation_z(-0.28) * Quat::from_rotation_x(-0.40),
                "lowerarm_l" | "forearm_l" => Quat::from_rotation_x(-0.12),
                "thigh_l" => Quat::from_rotation_x(0.26),
                "calf_l" | "shin_l" => Quat::from_rotation_x(0.0),
                "thigh_r" => Quat::from_rotation_x(-0.26),
                "calf_r" | "shin_r" => Quat::from_rotation_x(0.28),
                _ => Quat::IDENTITY,
            },
        };
        let local = Mat4::from_rotation_translation(rot, bone.local_translation);
        let parent_m = bone
            .parent
            .and_then(|p| model.get(p as usize).copied())
            .unwrap_or(Mat4::IDENTITY);
        model[i] = parent_m * local;
        skin[i] = model[i] * bone.inverse_bind_matrix;
    }
    skin
}

fn apply_skin_to_mesh(mesh: &mut BakedMesh, skin_mats: &[Mat4]) {
    let has_tangents = mesh.tangents.len() == mesh.positions.len();
    for i in 0..mesh.positions.len() {
        let p = mesh.positions[i];
        let n = mesh.normals[i];
        let t = if has_tangents {
            mesh.tangents[i]
        } else {
            glam::Vec4::X
        };
        let ji = mesh.joint_indices[i];
        let jw = mesh.joint_weights[i];
        let mut ap = Vec3::ZERO;
        let mut an = Vec3::ZERO;
        let mut at = Vec3::ZERO;
        for k in 0..4 {
            let w = jw[k];
            if w > 1e-6
                && let Some(m) = skin_mats.get(ji[k] as usize)
            {
                ap += m.transform_point3(p) * w;
                an += m.transform_vector3(n) * w;
                if has_tangents {
                    at += m.transform_vector3(t.truncate()) * w;
                }
            }
        }
        mesh.positions[i] = ap;
        let skinned_n = an.normalize_or(n);
        mesh.normals[i] = skinned_n;
        if has_tangents {
            // Re-orthogonalize skinned tangent against skinned normal, preserving handedness.
            let ortho = (at - skinned_n * at.dot(skinned_n)).normalize_or(t.truncate());
            mesh.tangents[i] = ortho.extend(t.w);
        }
    }
}

#[allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::similar_names,
    clippy::many_single_char_names
)]
/// Render a standard built-in outfit to a PNG.
pub fn render_lookdev_wardrobe(
    pack: &BodyPack,
    skin_cache: &CanonicalSkinCache,
    spec: &CharacterSpec,
    wardrobe: &WardrobeSpec,
    hair_style: HairStyle,
    framing: LookdevFraming,
    pose: LookdevPose,
    yaw_rad: f32,
    wind: Vec3,
    out_path: &Path,
) -> Result<()> {
    let mut spec = spec.clone();
    spec.lod = LodLevel::Lod0Hero;
    let equipped = assemble_wardrobe(pack, &spec, wardrobe, &EquipmentLoadout::default())?;
    let view = ReviewView {
        yaw_rad,
        framing,
        pose,
        wind,
        hair_style,
        ..ReviewView::default()
    };
    let img = render_review_view(
        pack,
        skin_cache,
        equipped,
        &MaterialSynthCatalog::with_builtins(),
        &view,
    )?;
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    img.save(out_path)?;
    Ok(())
}

/// Shading used to inspect a character.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum ReviewShading {
    /// Render the final material maps.
    #[default]
    Material,
    /// Render opaque surfaces in neutral matte gray.
    Clay,
    /// Show a checker on opaque surfaces to inspect texture coordinates.
    Checker,
}

/// Settings for one headless view of an already assembled character.
pub struct ReviewView {
    /// Orbit angle in radians. Zero looks towards the front of the character.
    pub yaw_rad: f32,
    /// Camera crop.
    pub framing: LookdevFraming,
    /// Skeletal pose to apply before settling cloth.
    pub pose: LookdevPose,
    /// Wind velocity for cloth settling.
    pub wind: Vec3,
    /// Hair style to display.
    pub hair_style: HairStyle,
    /// Surface inspection mode.
    pub shading: ReviewShading,
    /// Exact mesh names to show. An empty selection shows the entire character.
    pub pieces: Vec<String>,
}

impl Default for ReviewView {
    fn default() -> Self {
        Self {
            yaw_rad: 0.0,
            framing: LookdevFraming::FullBody,
            pose: LookdevPose::Idle,
            wind: Vec3::ZERO,
            hair_style: HairStyle::ShortCrop,
            shading: ReviewShading::Material,
            pieces: Vec::new(),
        }
    }
}

/// Render an assembled outfit, including downstream equipment and material recipes.
/// Supply the pack and skin cache used to generate the character.
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::many_single_char_names
)]
pub fn render_review_view(
    pack: &BodyPack,
    skin_cache: &CanonicalSkinCache,
    mut equipped: EquippedCharacter,
    mat_catalog: &MaterialSynthCatalog,
    view: &ReviewView,
) -> Result<image::RgbaImage> {
    let spec = &equipped.character.spec;
    let ReviewView {
        hair_style,
        framing,
        pose,
        yaw_rad,
        wind,
        ..
    } = *view;

    // Rigid attachments use bone-local meshes. Convert to the same bind space as
    // the skinned equipment so pose, materials, shadows and isolation all agree.
    let skinned_count = equipped.skinned_equipment.len();
    for att in &equipped.rigid_attachments {
        let bone = &equipped.character.skeleton.bones[usize::from(att.parent_bone)];
        let transform = bone.inverse_bind_matrix.inverse()
            * Mat4::from_rotation_translation(att.bone_local_rotation, att.bone_local_translation);
        let n = att.positions.len();
        equipped.skinned_equipment.push(BakedMesh {
            name: att.name.clone(),
            positions: att
                .positions
                .iter()
                .map(|&p| transform.transform_point3(p))
                .collect(),
            normals: att
                .normals
                .iter()
                .map(|&v| transform.transform_vector3(v))
                .collect(),
            tangents: att
                .tangents
                .iter()
                .map(|v| transform.transform_vector3(v.truncate()).extend(v.w))
                .collect(),
            uvs: att.uvs.clone(),
            indices: att.indices.clone(),
            joint_indices: vec![[att.parent_bone, 0, 0, 0]; n],
            joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; n],
            morph_targets: Vec::new(),
            material: att.material.clone(),
            colors: Vec::new(),
        });
    }

    // Compute posed skin matrices (for Bind, Idle, or WalkStride verification!)
    let skin_mats = eval_pose_skin_matrices(&equipped.character.skeleton, pose);
    let capsules = if equipped.cloth_colliders.is_empty() {
        rest_pose_capsules(&equipped.character.colliders)
    } else if pose == LookdevPose::Bind {
        rest_cloth_capsules(&equipped.cloth_colliders)
    } else {
        posed_cloth_capsules(&equipped.cloth_colliders, &skin_mats)
    };

    let PortraitMeshes {
        eyes: mut eye_mesh,
        lashes: mut lash_mesh,
        tears: mut tear_mesh,
        brows: mut brow_mesh,
        hair: mut hair_mesh,
        mut hair_cards,
        beard: mut beard_mesh,
        mut beard_cards,
    } = PortraitMeshes::build(
        &equipped.character,
        &pack.mesh,
        hair_style,
        equipped.hair_clip_mode,
    );

    // Skin non-simulated equipment & body into the requested pose
    if pose != LookdevPose::Bind {
        apply_skin_to_mesh(&mut equipped.character.body_mesh, &skin_mats);
        for aux in &mut equipped.character.aux_meshes {
            apply_skin_to_mesh(aux, &skin_mats);
        }
        for eq in &mut equipped.skinned_equipment {
            if !equipped
                .simulated_cloth
                .iter()
                .any(|c| c.mesh_name == eq.name)
            {
                apply_skin_to_mesh(eq, &skin_mats);
            }
        }
    }

    // Settle all simulated cloth panels under gravity + breeze against posed body capsules!
    for cloth in &equipped.simulated_cloth {
        let mut state = ClothSimState::new(cloth);
        if pose == LookdevPose::Bind {
            state.settle_offline(cloth, &capsules, wind, 55);
        } else {
            let mut targets = vec![Vec3::ZERO; cloth.rest_positions.len()];
            cloth.compute_skinned_targets(&skin_mats, &mut targets);
            state.reset_to_pose(&targets);
            for _ in 0..55 {
                state.step(cloth, &targets, &capsules, wind, 1.0 / 60.0);
            }
        }
        if let Some(mesh) = equipped
            .skinned_equipment
            .iter_mut()
            .find(|m| m.name == cloth.mesh_name)
        {
            mesh.positions.copy_from_slice(&state.positions);
            mesh.normals.copy_from_slice(&state.normals);
        }
    }

    // Synthesize Ashlar-keyed PBR texture sets (512px albedo + normal + ORM) for every equipment mesh!
    let mut bindings = Vec::new();
    let mut eq_textures: Vec<PbrTextureSet> = Vec::new();
    let mut eq_indices = Vec::new();
    for (i, mesh) in equipped.skinned_equipment.iter_mut().enumerate() {
        let size = if i < skinned_count { 512 } else { 256 };
        let index = bindings
            .iter()
            .position(|(key, resolution)| key == &mesh.material && *resolution == size)
            .map_or_else(
                || -> Result<usize> {
                    eq_textures.push(mat_catalog.synthesize(&mesh.material, size)?);
                    bindings.push((mesh.material.clone(), size));
                    Ok(bindings.len() - 1)
                },
                Ok,
            )?;
        let scale = Vec2::from_array(eq_textures[index].uv_scale);
        for uv in &mut mesh.uvs {
            *uv *= scale;
        }
        eq_indices.push(index);
    }

    let skin_tex = generate_skin_textures_cached(
        skin_cache,
        &spec.appearance,
        equipped.character.eyes,
        spec.phenotype.age,
        spec.seed,
    );
    let sss_lut = build_cpu_sss_lut(128);
    let eye_tex = generate_eye_texture(&spec.appearance, 512);
    let lash_tex = generate_eyelash_texture(&spec.appearance, 512);
    let brow_tex = generate_eyebrow_texture(&spec.appearance, 512);
    let hair_tex = generate_hair_textures(&spec.appearance, 512);
    let beard_tex = generate_beard_texture(&spec.appearance, 512);
    let hair_card_tex = generate_hair_card_atlas(&spec.appearance, 1024);
    let beard_card_tex = generate_beard_card_atlas(&spec.appearance, 1024);

    if pose != LookdevPose::Bind {
        if let Some(m) = &mut eye_mesh {
            apply_skin_to_mesh(m, &skin_mats);
        }
        if let Some(m) = &mut lash_mesh {
            apply_skin_to_mesh(m, &skin_mats);
        }
        if let Some(m) = &mut tear_mesh {
            apply_skin_to_mesh(m, &skin_mats);
        }
        apply_skin_to_mesh(&mut brow_mesh, &skin_mats);
        if let Some(m) = &mut hair_mesh {
            apply_skin_to_mesh(m, &skin_mats);
        }
        if let Some(m) = &mut hair_cards {
            apply_skin_to_mesh(m, &skin_mats);
        }
        if let Some(m) = &mut beard_mesh {
            apply_skin_to_mesh(m, &skin_mats);
        }
        if let Some(m) = &mut beard_cards {
            apply_skin_to_mesh(m, &skin_mats);
        }
    }

    let mut surfaces: Vec<DrawSurface<'_>> = Vec::new();
    surfaces.push(DrawSurface {
        mesh: &equipped.character.body_mesh,
        albedo: Some(&skin_tex.albedo),
        normal: Some(&skin_tex.normal),
        orm: Some(&skin_tex.orm),
        flat_color: Vec3::ONE,
        flat_alpha: 1.0,
        roughness: 0.45,
        metallic: 0.0,
        sheen: 0.0,
        alpha_blend: false,
        cast_shadow: true,
        double_sided: false,
        repeat_u: false,
        repeat_v: false,
        is_skin: true,
        is_eye: false,
        is_hair: false,
    });
    for aux in &equipped.character.aux_meshes {
        let fb = aux.material.fallback.base_color;
        surfaces.push(DrawSurface {
            mesh: aux,
            albedo: None,
            normal: None,
            orm: None,
            flat_color: Vec3::new(fb[0], fb[1], fb[2]),
            flat_alpha: 1.0,
            roughness: aux.material.fallback.roughness,
            metallic: aux.material.fallback.metallic,
            sheen: 0.0,
            alpha_blend: false,
            cast_shadow: false,
            double_sided: false,
            repeat_u: false,
            repeat_v: false,
            is_skin: false,
            is_eye: false,
            is_hair: false,
        });
    }
    if let Some(em) = &eye_mesh {
        surfaces.push(DrawSurface {
            mesh: em,
            albedo: Some(&eye_tex),
            normal: None,
            orm: None,
            flat_color: Vec3::ONE,
            flat_alpha: 1.0,
            roughness: 0.04,
            metallic: 0.0,
            sheen: 0.0,
            alpha_blend: false,
            cast_shadow: false,
            double_sided: false,
            repeat_u: false,
            repeat_v: false,
            is_skin: false,
            is_eye: true,
            is_hair: false,
        });
    }
    if let Some(tm) = &tear_mesh {
        surfaces.push(DrawSurface {
            mesh: tm,
            albedo: None,
            normal: None,
            orm: None,
            flat_color: Vec3::new(0.46, 0.14, 0.15),
            flat_alpha: 0.58,
            roughness: 0.03,
            metallic: 0.0,
            sheen: 0.0,
            alpha_blend: true,
            cast_shadow: false,
            double_sided: false,
            repeat_u: false,
            repeat_v: false,
            is_skin: false,
            is_eye: true,
            is_hair: false,
        });
    }
    if let Some(lm) = &lash_mesh {
        surfaces.push(DrawSurface {
            mesh: lm,
            albedo: Some(&lash_tex),
            normal: None,
            orm: None,
            flat_color: Vec3::ONE,
            flat_alpha: 1.0,
            roughness: 0.58,
            metallic: 0.0,
            sheen: 0.0,
            alpha_blend: true,
            cast_shadow: true,
            double_sided: true,
            repeat_u: false,
            repeat_v: false,
            is_skin: false,
            is_eye: false,
            is_hair: false,
        });
    }
    surfaces.push(DrawSurface {
        mesh: &brow_mesh,
        albedo: Some(&brow_tex),
        normal: None,
        orm: None,
        flat_color: Vec3::ONE,
        flat_alpha: 1.0,
        roughness: 0.62,
        metallic: 0.0,
        sheen: 0.0,
        alpha_blend: true,
        cast_shadow: false,
        double_sided: true,
        repeat_u: false,
        repeat_v: false,
        is_skin: false,
        is_eye: false,
        is_hair: true,
    });
    if let Some(hm) = &hair_mesh {
        surfaces.push(DrawSurface {
            mesh: hm,
            albedo: Some(&hair_tex.albedo),
            normal: Some(&hair_tex.normal),
            orm: None,
            flat_color: Vec3::ONE,
            flat_alpha: 1.0,
            roughness: 0.70,
            metallic: 0.0,
            sheen: 0.0,
            alpha_blend: false,
            cast_shadow: true,
            double_sided: false,
            repeat_u: true,
            repeat_v: false,
            is_skin: false,
            is_eye: false,
            is_hair: false,
        });
    }
    if let Some(hcm) = &hair_cards {
        surfaces.push(DrawSurface {
            mesh: hcm,
            albedo: Some(&hair_card_tex.albedo),
            normal: Some(&hair_card_tex.normal),
            orm: None,
            flat_color: Vec3::ONE,
            flat_alpha: 1.0,
            roughness: 0.44,
            metallic: 0.0,
            sheen: 0.0,
            alpha_blend: true,
            cast_shadow: false,
            double_sided: true,
            repeat_u: false,
            repeat_v: false,
            is_skin: false,
            is_eye: false,
            is_hair: true,
        });
    }
    if let Some(bm) = &beard_mesh {
        surfaces.push(DrawSurface {
            mesh: bm,
            albedo: Some(&beard_tex.albedo),
            normal: Some(&beard_tex.normal),
            orm: None,
            flat_color: Vec3::ONE,
            flat_alpha: 1.0,
            roughness: 0.78,
            metallic: 0.0,
            sheen: 0.0,
            alpha_blend: true,
            cast_shadow: false,
            double_sided: false,
            repeat_u: true,
            repeat_v: false,
            is_skin: false,
            is_eye: false,
            is_hair: false,
        });
    }
    if let Some(bcm) = &beard_cards {
        surfaces.push(DrawSurface {
            mesh: bcm,
            albedo: Some(&beard_card_tex.albedo),
            normal: Some(&beard_card_tex.normal),
            orm: None,
            flat_color: Vec3::ONE,
            flat_alpha: 1.0,
            roughness: 0.76,
            metallic: 0.0,
            sheen: 0.0,
            alpha_blend: true,
            cast_shadow: false,
            double_sided: true,
            repeat_u: false,
            repeat_v: false,
            is_skin: false,
            is_eye: false,
            is_hair: false,
        });
    }
    for (eq, index) in equipped.skinned_equipment.iter().zip(eq_indices) {
        let tex = &eq_textures[index];
        surfaces.push(DrawSurface {
            mesh: eq,
            albedo: Some(&tex.albedo),
            normal: Some(&tex.normal),
            orm: Some(&tex.orm),
            flat_color: Vec3::ONE,
            flat_alpha: 1.0,
            roughness: eq.material.fallback.roughness,
            metallic: eq.material.fallback.metallic,
            sheen: tex.sheen,
            alpha_blend: false,
            cast_shadow: true,
            double_sided: eq.material.is_double_sided(),
            repeat_u: true,
            repeat_v: eq.material.repeats_v(),
            is_skin: false,
            is_eye: false,
            is_hair: false,
        });
    }

    for name in &view.pieces {
        ensure!(
            surfaces.iter().any(|s| s.mesh.name == *name),
            "unknown preview piece {name:?}. Available meshes: {}",
            surfaces
                .iter()
                .map(|s| s.mesh.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if !view.pieces.is_empty() {
        surfaces.retain(|s| view.pieces.contains(&s.mesh.name));
    }
    if view.shading != ReviewShading::Material {
        for surface in surfaces.iter_mut().filter(|s| !s.alpha_blend) {
            surface.flat_color = Vec3::splat(0.48);
            surface.albedo = None;
            surface.normal = None;
            surface.orm = None;
            surface.metallic = 0.0;
            surface.roughness = 0.85;
            surface.sheen = 0.0;
            surface.is_skin = false;
            surface.is_eye = false;
            surface.is_hair = false;
        }
    }
    let shading = view.shading;

    // 2x2 supersampled (1536x1536 -> 768x768) telephoto studio camera
    let out_w = 768usize;
    let out_h = 768usize;
    let w = out_w * 2;
    let h = out_h * 2;
    let head_y = equipped
        .character
        .eyes
        .map_or(spec.phenotype.height_m * 0.90, |[l, r]| {
            f32::midpoint(l.center.y, r.center.y) - 0.02
        });
    let (target, dist, cam_y_off, sm_half) = match framing {
        LookdevFraming::Portrait => (Vec3::new(0.0, head_y, 0.02), 0.65_f32, 0.015_f32, 0.28_f32),
        LookdevFraming::Bust => (
            Vec3::new(0.0, spec.phenotype.height_m * 0.74, 0.01),
            1.42_f32,
            0.05_f32,
            0.62_f32,
        ),
        LookdevFraming::FullBody => (
            Vec3::new(0.0, spec.phenotype.height_m * 0.50, 0.0),
            3.45_f32,
            0.08_f32,
            1.20_f32,
        ),
    };
    let cam_pos = target + Vec3::new(dist * yaw_rad.sin(), cam_y_off, dist * yaw_rad.cos());
    #[allow(deprecated)]
    let view = Mat4::look_at_rh(cam_pos, target, Vec3::Y);
    #[allow(deprecated)]
    let proj = Mat4::perspective_rh(34.0_f32.to_radians(), 1.0, 0.05, 16.0);
    let vp = proj * view;

    // Dramatic Rembrandt 3-point lighting with real cast shadows from key light
    let key_dir = Vec3::new(0.58, 0.58, 0.57).normalize();
    let key_col = Vec3::new(2.55, 2.38, 2.16);
    let fill_dir = Vec3::new(-0.74, 0.28, 0.61).normalize();
    let fill_col = Vec3::new(0.46, 0.58, 0.76);
    let rim_dir = Vec3::new(-0.34, 0.58, -0.74).normalize();
    let rim_col = Vec3::new(1.65, 1.46, 1.20);

    // 1. Render 1024x1024 orthographic key-light shadow depth map
    let sm_res = 1024usize;
    let light_pos = target + key_dir * (sm_half * 3.2);
    #[allow(deprecated)]
    let light_view = Mat4::look_at_rh(light_pos, target, Vec3::Y);
    #[allow(deprecated)]
    let light_proj =
        Mat4::orthographic_rh(-sm_half, sm_half, -sm_half, sm_half, 0.1, sm_half * 6.5);
    let light_vp = light_proj * light_view;
    let mut shadow_map = vec![f32::INFINITY; sm_res * sm_res];

    for surf in &surfaces {
        if !surf.cast_shadow {
            continue;
        }
        let m = surf.mesh;
        for tri in m.indices.as_chunks::<3>().0 {
            let p0 = m.positions[tri[0] as usize];
            let p1 = m.positions[tri[1] as usize];
            let p2 = m.positions[tri[2] as usize];
            let c0 = light_vp * Vec4::new(p0.x, p0.y, p0.z, 1.0);
            let c1 = light_vp * Vec4::new(p1.x, p1.y, p1.z, 1.0);
            let c2 = light_vp * Vec4::new(p2.x, p2.y, p2.z, 1.0);
            let s0 = Vec2::new(
                (c0.x * 0.5 + 0.5) * sm_res as f32,
                (0.5 - c0.y * 0.5) * sm_res as f32,
            );
            let s1 = Vec2::new(
                (c1.x * 0.5 + 0.5) * sm_res as f32,
                (0.5 - c1.y * 0.5) * sm_res as f32,
            );
            let s2 = Vec2::new(
                (c2.x * 0.5 + 0.5) * sm_res as f32,
                (0.5 - c2.y * 0.5) * sm_res as f32,
            );
            let area = edge_fn(s0, s1, s2);
            if area.abs() < 1e-5 {
                continue;
            }
            let inv_area = 1.0 / area;
            let min_x = s0.x.min(s1.x).min(s2.x).floor().max(0.0) as usize;
            let max_x = (s0.x.max(s1.x).max(s2.x).ceil() as usize).min(sm_res - 1);
            let min_y = s0.y.min(s1.y).min(s2.y).floor().max(0.0) as usize;
            let max_y = (s0.y.max(s1.y).max(s2.y).ceil() as usize).min(sm_res - 1);
            let uv0 = m.uvs[tri[0] as usize];
            let uv1 = m.uvs[tri[1] as usize];
            let uv2 = m.uvs[tri[2] as usize];
            for py in min_y..=max_y {
                let fy = py as f32 + 0.5;
                for px in min_x..=max_x {
                    let pt = Vec2::new(px as f32 + 0.5, fy);
                    let b0 = edge_fn(s1, s2, pt) * inv_area;
                    let b1 = edge_fn(s2, s0, pt) * inv_area;
                    let b2 = edge_fn(s0, s1, pt) * inv_area;
                    if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                        continue;
                    }
                    let z = c0.z * b0 + c1.z * b1 + c2.z * b2;
                    let idx = py * sm_res + px;
                    if z >= shadow_map[idx] {
                        continue;
                    }
                    if surf.alpha_blend
                        && let Some(img) = surf.albedo
                    {
                        let uv = uv0 * b0 + uv1 * b1 + uv2 * b2;
                        if sample_addressed(img, uv, surf.repeat_u, surf.repeat_v).w < 0.72 {
                            continue;
                        }
                    }
                    shadow_map[idx] = z;
                }
            }
        }
    }

    // 2. Main camera pass: subtle studio vignette backdrop + 2-pass opaque/core -> soft alpha blend
    let mut color_buf = vec![Vec3::ZERO; w * h];
    for py in 0..h {
        let dy = (py as f32 / h as f32 - 0.45) * 2.0;
        for px in 0..w {
            let dx = (px as f32 / w as f32 - 0.5) * 2.0;
            let vig = (1.0 - (dx * dx + dy * dy) * 0.35).clamp(0.35, 1.0);
            color_buf[py * w + px] = Vec3::new(0.036, 0.044, 0.058) * vig;
        }
    }
    let mut depth_buf = vec![f32::INFINITY; w * h];

    let sample_shadow = |pos: Vec3, n: Vec3| -> f32 {
        let biased = pos + n * 0.0036 + key_dir * 0.0028;
        let lc = light_vp * Vec4::new(biased.x, biased.y, biased.z, 1.0);
        let sx = (lc.x * 0.5 + 0.5) * sm_res as f32;
        let sy = (0.5 - lc.y * 0.5) * sm_res as f32;
        let ix = sx.floor() as i32;
        let iy = sy.floor() as i32;
        if ix < 4 || iy < 4 || ix >= (sm_res as i32 - 4) || iy >= (sm_res as i32 - 4) {
            return 1.0;
        }
        // Smooth 5x5 wide-radius PCF soft studio softbox penumbra (zero blocky stair-steps!)
        let mut lit = 0.0_f32;
        let mut w_sum = 0.0_f32;
        for oy in -2..=2i32 {
            for ox in -2..=2i32 {
                let gw = 1.0 / (1.0 + (ox * ox + oy * oy) as f32 * 0.35);
                let sx_i = (ix + ox * 2).clamp(0, sm_res as i32 - 1) as usize;
                let sy_i = (iy + oy * 2).clamp(0, sm_res as i32 - 1) as usize;
                let sd = shadow_map[sy_i * sm_res + sx_i];
                if lc.z <= sd {
                    lit += gw;
                }
                w_sum += gw;
            }
        }
        0.34 + 0.66 * (lit / w_sum)
    };

    // Per-pixel 8-layer A-buffer for exact front-to-back Porter-Duff compositing of translucent
    // hair strands, bangs, eyelashes, eyebrows, and beard wisps (ZERO alpha-cutoff steps or overflow!).
    let empty_sample = AlphaSample {
        z: f32::INFINITY,
        rgb: Vec3::ZERO,
        a: 0.0,
    };
    let mut a_buf: Vec<[AlphaSample; 8]> = vec![[empty_sample; 8]; w * h];

    // Pass 0: Opaque surfaces (writes depth buffer & base color)
    // Pass 1: Translucent/feathered hair, beard, lashes, brows, tear meniscus -> depth-sorted A-buffer!
    for pass in 0..2u8 {
        for surf in &surfaces {
            if pass == 0 && surf.alpha_blend {
                continue;
            }
            if pass == 1 && !surf.alpha_blend {
                continue;
            }
            let m = surf.mesh;
            for tri in m.indices.as_chunks::<3>().0 {
                let i0 = tri[0] as usize;
                let i1 = tri[1] as usize;
                let i2 = tri[2] as usize;
                let p0 = m.positions[i0];
                let p1 = m.positions[i1];
                let p2 = m.positions[i2];

                let c0 = vp * Vec4::new(p0.x, p0.y, p0.z, 1.0);
                let c1 = vp * Vec4::new(p1.x, p1.y, p1.z, 1.0);
                let c2 = vp * Vec4::new(p2.x, p2.y, p2.z, 1.0);
                if c0.w <= 0.01 || c1.w <= 0.01 || c2.w <= 0.01 {
                    continue;
                }
                let iw0 = 1.0 / c0.w;
                let iw1 = 1.0 / c1.w;
                let iw2 = 1.0 / c2.w;
                let s0 = Vec2::new(
                    (c0.x * iw0 * 0.5 + 0.5) * w as f32,
                    (0.5 - c0.y * iw0 * 0.5) * h as f32,
                );
                let s1 = Vec2::new(
                    (c1.x * iw1 * 0.5 + 0.5) * w as f32,
                    (0.5 - c1.y * iw1 * 0.5) * h as f32,
                );
                let s2 = Vec2::new(
                    (c2.x * iw2 * 0.5 + 0.5) * w as f32,
                    (0.5 - c2.y * iw2 * 0.5) * h as f32,
                );

                let area = edge_fn(s0, s1, s2);
                if !surf.double_sided && area <= 0.0 {
                    continue;
                }
                if area.abs() < 0.05 {
                    continue;
                }
                let inv_area = 1.0 / area;

                let min_x = s0.x.min(s1.x).min(s2.x).floor().max(0.0) as usize;
                let max_x = (s0.x.max(s1.x).max(s2.x).ceil() as usize).min(w - 1);
                let min_y = s0.y.min(s1.y).min(s2.y).floor().max(0.0) as usize;
                let max_y = (s0.y.max(s1.y).max(s2.y).ceil() as usize).min(h - 1);

                let n0 = m.normals[i0];
                let n1 = m.normals[i1];
                let n2 = m.normals[i2];
                let t0 = m.tangents[i0];
                let t1 = m.tangents[i1];
                let t2 = m.tangents[i2];
                let uv0 = m.uvs[i0];
                let uv1 = m.uvs[i1];
                let uv2 = m.uvs[i2];
                let z0 = c0.z * iw0;
                let z1 = c1.z * iw1;
                let z2 = c2.z * iw2;

                for py in min_y..=max_y {
                    let fy = py as f32 + 0.5;
                    for px in min_x..=max_x {
                        let pt = Vec2::new(px as f32 + 0.5, fy);
                        let mut b0 = edge_fn(s1, s2, pt) * inv_area;
                        let mut b1 = edge_fn(s2, s0, pt) * inv_area;
                        let mut b2 = edge_fn(s0, s1, pt) * inv_area;
                        if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                            continue;
                        }
                        let z = z0 * b0 + z1 * b1 + z2 * b2;
                        let pidx = py * w + px;
                        if z >= depth_buf[pidx] {
                            continue;
                        }
                        let pw0 = b0 * iw0;
                        let pw1 = b1 * iw1;
                        let pw2 = b2 * iw2;
                        let pw_sum = pw0 + pw1 + pw2;
                        if !(pw_sum > 1e-12 && pw_sum.is_finite()) {
                            continue;
                        }
                        let inv_pw = 1.0 / pw_sum;
                        b0 = pw0 * inv_pw;
                        b1 = pw1 * inv_pw;
                        b2 = pw2 * inv_pw;

                        let uv = uv0 * b0 + uv1 * b1 + uv2 * b2;
                        if !uv.is_finite() {
                            continue;
                        }
                        let (albedo, alpha) = if let Some(img) = surf.albedo {
                            let s = if surf.is_hair && !surf.repeat_u {
                                // Subtle 3-tap horizontal pre-filter mimics GPU anisotropic mipmapping
                                // on fine 1024px hair fibers (silky smooth diagonal strands!)
                                let du = 0.000_65_f32;
                                let s_c = sample_rgba_bilinear(img, uv, false);
                                let s_l =
                                    sample_rgba_bilinear(img, Vec2::new(uv.x - du, uv.y), false);
                                let s_r =
                                    sample_rgba_bilinear(img, Vec2::new(uv.x + du, uv.y), false);
                                s_c * 0.5 + (s_l + s_r) * 0.25
                            } else {
                                sample_addressed(img, uv, surf.repeat_u, surf.repeat_v)
                            };
                            (Vec3::new(s.x, s.y, s.z), s.w * surf.flat_alpha)
                        } else {
                            (
                                if shading == ReviewShading::Checker {
                                    let cell = (uv * 16.0).floor().as_ivec2();
                                    if (cell.x + cell.y).rem_euclid(2) == 0 {
                                        Vec3::splat(0.72)
                                    } else {
                                        Vec3::splat(0.12)
                                    }
                                } else {
                                    surf.flat_color
                                },
                                surf.flat_alpha,
                            )
                        };
                        if !alpha.is_finite() {
                            continue;
                        }

                        if surf.alpha_blend {
                            if alpha < 0.05 {
                                continue;
                            }
                            // Fast early reject if already behind all 8 closer A-buffer layers
                            if z >= a_buf[pidx][7].z {
                                continue;
                            }
                        } else {
                            depth_buf[pidx] = z;
                        }

                        let pos = p0 * b0 + p1 * b1 + p2 * b2;
                        let mut n = (n0 * b0 + n1 * b1 + n2 * b2).normalize_or(Vec3::Y);
                        if surf.double_sided && area < 0.0 {
                            n = -n;
                        }
                        let tan4 = t0 * b0 + t1 * b1 + t2 * b2;
                        let t_vec = tan4.truncate().normalize_or(Vec3::X);
                        let b_vec = n.cross(t_vec).normalize_or(Vec3::Y) * tan4.w.signum();

                        if let Some(nimg) = surf.normal {
                            let nt = if surf.is_hair && !surf.repeat_u {
                                let du = 0.000_75_f32;
                                let nc = sample_rgba_bilinear(nimg, uv, false);
                                let nl =
                                    sample_rgba_bilinear(nimg, Vec2::new(uv.x - du, uv.y), false);
                                let nr =
                                    sample_rgba_bilinear(nimg, Vec2::new(uv.x + du, uv.y), false);
                                nc * 0.5 + (nl + nr) * 0.25
                            } else {
                                sample_addressed(nimg, uv, surf.repeat_u, surf.repeat_v)
                            };
                            let nx = nt.x * 2.0 - 1.0;
                            let ny = nt.y * 2.0 - 1.0;
                            let nz = nt.z * 2.0 - 1.0;
                            n = (t_vec * nx + b_vec * ny + n * nz).normalize_or(n);
                        }

                        let (ao, rough, metal) = if let Some(oimg) = surf.orm {
                            let o = sample_addressed(oimg, uv, surf.repeat_u, surf.repeat_v);
                            (o.x, o.y.clamp(0.14, 0.96), o.z.clamp(0.0, 1.0))
                        } else {
                            (1.0, surf.roughness, surf.metallic)
                        };

                        let v_dir = (cam_pos - pos).normalize_or(Vec3::Z);
                        let ndv = n.dot(v_dir).clamp(0.0, 1.0);
                        let key_vis = if surf.is_eye {
                            1.0
                        } else {
                            sample_shadow(pos, n)
                        };

                        let hemi = (n.y * 0.5 + 0.5).clamp(0.0, 1.0);
                        let amb =
                            Vec3::new(0.08, 0.095, 0.12).lerp(Vec3::new(0.24, 0.26, 0.31), hemi);
                        let mut lit = albedo * (1.0 - metal * 0.85) * amb * ao;
                        // Studio sky/horizon metallic environment reflection so forged steel gleams!
                        if metal > 0.05 {
                            let refl = (-v_dir).reflect(n);
                            let env_up = (refl.y * 0.5 + 0.5).clamp(0.0, 1.0);
                            let env_col = Vec3::new(0.12, 0.14, 0.18)
                                .lerp(Vec3::new(0.58, 0.62, 0.70), env_up.powf(1.4));
                            let fresnel = 0.25 + 0.75 * (1.0 - ndv).powf(4.0);
                            lit += albedo * env_col * metal * fresnel * (1.1 - rough * 0.7) * ao;
                        }

                        for (li, (l_dir, l_col)) in
                            [(key_dir, key_col), (fill_dir, fill_col), (rim_dir, rim_col)]
                                .into_iter()
                                .enumerate()
                        {
                            let vis = if li == 0 { key_vis } else { 1.0 };
                            let ndl = n.dot(l_dir);
                            let lambert = ndl.max(0.0);
                            let diff = if surf.is_skin {
                                let eff_ndl = ndl * vis;
                                let lut_uv = Vec2::new(eff_ndl * 0.5 + 0.5, 0.38);
                                let pre = sample_rgba_bilinear(&sss_lut, lut_uv, false);
                                let pre_rgb = Vec3::new(pre.x, pre.y, pre.z);
                                let term = (-((eff_ndl - 0.04) / 0.24).powi(2)).exp();
                                let hemo = Vec3::new(0.42, 0.08, 0.04) * term * 0.14;
                                albedo * (pre_rgb + hemo)
                            } else if surf.is_hair {
                                // Dual-scattering wrap diffuse for real fibrous hair volume
                                let wrap_ndl = ((ndl + 0.35) / 1.35).clamp(0.0, 1.0);
                                let root_ao = 0.72 + 0.28 * (uv.y * 1.4).clamp(0.0, 1.0);
                                albedo * wrap_ndl * root_ao * (0.45 + 0.55 * vis)
                            } else {
                                albedo * (1.0 - metal * 0.88) * lambert * vis
                            };

                            let h_vec = (l_dir + v_dir).normalize_or(n);
                            let ndh = n.dot(h_vec).max(0.0);
                            let spec = if surf.is_eye {
                                Vec3::splat(ndh.powf(260.0) * 3.0 * vis)
                            } else if surf.is_hair {
                                // Marschner R + TRT + TT lobes with smooth continuous per-fiber
                                // tangent variation (zero floor() stepping or moiré cross-hatching!)
                                let jitter = (uv.x * 95.0).sin() * 0.50
                                    + (uv.x * 205.0 + 1.7).sin() * 0.35
                                    + (uv.x * 38.0 + uv.y * 2.4).sin() * 0.15;
                                let shift1 = -0.09 + jitter * 0.13;
                                let shift2 = 0.13 + jitter * 0.10;
                                let t1 = (b_vec + n * shift1).normalize_or(b_vec);
                                let t2 = (b_vec + n * shift2).normalize_or(b_vec);
                                let th1 = t1.dot(h_vec).clamp(-1.0, 1.0);
                                let th2 = t2.dot(h_vec).clamp(-1.0, 1.0);
                                let sin1 = (1.0 - th1 * th1).max(0.0).sqrt();
                                let sin2 = (1.0 - th2 * th2).max(0.0).sqrt();
                                let s1 = sin1.powf(110.0) * 0.085;
                                let s2 = sin2.powf(32.0) * 0.20;
                                // Subtle backlit TT transmission glint through silhouette strands
                                let back_l = (-l_dir).dot(v_dir).clamp(0.0, 1.0);
                                let tt = back_l.powf(5.0) * (1.0 - ndv).powf(2.0) * 0.28;
                                let root_ao = 0.65 + 0.35 * (uv.y * 1.4).clamp(0.0, 1.0);
                                (Vec3::new(1.0, 0.97, 0.93) * s1
                                    + (albedo * 2.8 + Vec3::new(0.026, 0.021, 0.017)) * (s2 + tt))
                                    * (ndl * 0.55 + 0.45).clamp(0.0, 1.0)
                                    * root_ao
                                    * (0.35 + 0.65 * vis)
                            } else {
                                let exp = (2.0 / (rough * rough * rough * rough).max(0.002) - 2.0)
                                    .clamp(4.0, 180.0);
                                let f0 = Vec3::splat(0.04).lerp(albedo, metal);
                                let base_s = ndh.powf(exp)
                                    * (0.04 + 0.08 * (1.0 - rough) + metal * 0.95)
                                    * lambert;
                                let sharp_s = if surf.is_skin {
                                    let oil = ((0.50 - rough) * 3.2).clamp(0.04, 1.0);
                                    ndh.powf(58.0) * oil * 0.14 * lambert
                                } else {
                                    0.0
                                };
                                (f0 * (1.0 + metal * 2.2) * base_s + Vec3::splat(sharp_s)) * vis
                            };

                            lit += (diff * (0.42 + 0.58 * ao) + spec) * l_col * 0.50;
                        }

                        // Grazing velvet/linen Charlie-sheen fuzz along cloth folds
                        if surf.sheen > 0.01 {
                            let grazing = (1.0 - ndv).powf(2.8);
                            let sheen_col = albedo * 1.35 + Vec3::splat(0.045);
                            lit += sheen_col * grazing * surf.sheen * 0.24 * ao;
                        }

                        if surf.is_eye {
                            let refl = (-v_dir).reflect(n);
                            let d_box = refl.dot(Vec3::new(0.56, 0.50, 0.66).normalize());
                            if d_box > 0.90 {
                                let s = ((d_box - 0.90) / 0.10).clamp(0.0, 1.0);
                                lit += Vec3::new(2.8, 2.6, 2.35) * (s * s);
                            }
                        }

                        if surf.is_skin {
                            let rim = (1.0 - ndv).powf(4.4);
                            lit += (albedo * 1.2 + Vec3::splat(0.14)) * rim * 0.08;
                        }

                        if !lit.is_finite() {
                            continue;
                        }
                        if pass == 1 {
                            // Insert into sorted front-to-back 8-layer per-pixel A-buffer
                            let slot = &mut a_buf[pidx];
                            let sample = AlphaSample {
                                z,
                                rgb: lit,
                                a: alpha.clamp(0.0, 1.0),
                            };
                            if z < slot[7].z {
                                let mut pos_i = 7usize;
                                while pos_i > 0 && z < slot[pos_i - 1].z {
                                    slot[pos_i] = slot[pos_i - 1];
                                    pos_i -= 1;
                                }
                                slot[pos_i] = sample;
                            }
                        } else {
                            color_buf[pidx] = lit;
                        }
                    }
                }
            }
        }
    }

    // Resolve per-pixel A-buffer front-to-back over opaque color_buf (exact Porter-Duff Over!)
    for (pidx, layers) in a_buf.iter().enumerate() {
        if layers[0].a <= 0.0 {
            continue;
        }
        let mut accum = Vec3::ZERO;
        let mut trans = 1.0_f32;
        for s in layers {
            if s.a <= 0.0 || !s.z.is_finite() {
                break;
            }
            accum += s.rgb * (s.a * trans);
            trans *= 1.0 - s.a;
            if trans < 0.01 {
                break;
            }
        }
        color_buf[pidx] = accum + color_buf[pidx] * trans;
    }

    let mut img = image::RgbaImage::new(out_w as u32, out_h as u32);
    for oy in 0..out_h {
        for ox in 0..out_w {
            let i00 = (oy * 2) * w + (ox * 2);
            let i10 = i00 + 1;
            let i01 = i00 + w;
            let i11 = i01 + 1;
            let avg = (color_buf[i00] + color_buf[i10] + color_buf[i01] + color_buf[i11]) * 0.25;
            let tm = aces_tonemap(avg);
            img.put_pixel(
                ox as u32,
                oy as u32,
                image::Rgba([to_srgb_u8(tm.x), to_srgb_u8(tm.y), to_srgb_u8(tm.z), 255]),
            );
        }
    }
    Ok(img)
}

#[inline]
fn edge_fn(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (c.x - a.x) * (b.y - a.y) - (c.y - a.y) * (b.x - a.x)
}

#[allow(clippy::many_single_char_names)]
fn sample_texel(img: &RgbaImage, px: usize, py: usize) -> Vec4 {
    let idx = (py * img.width as usize + px) * 4;
    let r = f32::from(img.data[idx]) / 255.0;
    let g = f32::from(img.data[idx + 1]) / 255.0;
    let b = f32::from(img.data[idx + 2]) / 255.0;
    let a = f32::from(img.data[idx + 3]) / 255.0;
    if img.is_srgb {
        Vec4::new(srgb_to_lin(r), srgb_to_lin(g), srgb_to_lin(b), a)
    } else {
        Vec4::new(r, g, b, a)
    }
}

#[allow(clippy::many_single_char_names)]
fn sample_rgba_bilinear(img: &RgbaImage, uv: Vec2, repeat_u: bool) -> Vec4 {
    sample_addressed(img, uv, repeat_u, false)
}

#[allow(clippy::many_single_char_names)]
fn sample_addressed(img: &RgbaImage, uv: Vec2, repeat_u: bool, repeat_v: bool) -> Vec4 {
    let w = img.width as usize;
    let h = img.height as usize;
    let u = if repeat_u {
        uv.x.rem_euclid(1.0)
    } else {
        uv.x.clamp(0.0, 0.9999)
    };
    let v = if repeat_v {
        uv.y.rem_euclid(1.0)
    } else {
        uv.y.clamp(0.0, 0.9999)
    };
    let fx = u * w as f32 - 0.5;
    let fy = v * h as f32 - 0.5;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let wrap_x = |x: i32| -> usize {
        if repeat_u {
            x.rem_euclid(w as i32) as usize
        } else {
            x.clamp(0, w as i32 - 1) as usize
        }
    };
    let address_y = |y: i32| -> usize {
        (if repeat_v {
            y.rem_euclid(h as i32)
        } else {
            y.clamp(0, h as i32 - 1)
        }) as usize
    };

    let x0u = wrap_x(x0);
    let x1u = wrap_x(x0 + 1);
    let y0u = address_y(y0);
    let y1u = address_y(y0 + 1);

    let c00 = sample_texel(img, x0u, y0u);
    let c10 = sample_texel(img, x1u, y0u);
    let c01 = sample_texel(img, x0u, y1u);
    let c11 = sample_texel(img, x1u, y1u);
    (c00.lerp(c10, tx)).lerp(c01.lerp(c11, tx), ty)
}

#[inline]
fn srgb_to_lin(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
#[allow(clippy::many_single_char_names)]
fn aces_tonemap(x: Vec3) -> Vec3 {
    let a = 2.51_f32;
    let b = 0.03_f32;
    let c = 2.43_f32;
    let d = 0.59_f32;
    let e = 0.14_f32;
    ((x * (a * x + Vec3::splat(b))) / (x * (c * x + Vec3::splat(d)) + Vec3::splat(e)))
        .clamp(Vec3::ZERO, Vec3::ONE)
}

#[inline]
fn to_srgb_u8(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Render a fitting sheet in front, side and rear order with a common crop and pose.
pub fn render_review_sheet(
    pack: &BodyPack,
    skin_cache: &CanonicalSkinCache,
    equipped: &EquippedCharacter,
    catalog: &MaterialSynthCatalog,
    mut view: ReviewView,
) -> Result<image::RgbaImage> {
    let starting_yaw = view.yaw_rad;
    let mut sheet = image::RgbaImage::new(768 * 3, 768);
    for (column, yaw) in [0.0, std::f32::consts::FRAC_PI_2, std::f32::consts::PI]
        .into_iter()
        .enumerate()
    {
        view.yaw_rad = starting_yaw + yaw;
        let frame = render_review_view(pack, skin_cache, equipped.clone(), catalog, &view)?;
        image::imageops::replace(
            &mut sheet,
            &frame,
            i64::from(frame.width()) * column as i64,
            0,
        );
    }
    Ok(sheet)
}

/// Export the fitting model in bind pose with its fitted facial details, groom and wardrobe materials.
pub fn export_review_glb(
    pack: &BodyPack,
    cache: &CanonicalSkinCache,
    equipped: &EquippedCharacter,
    catalog: &MaterialSynthCatalog,
    hair_style: HairStyle,
) -> Result<Vec<u8>> {
    let character = &equipped.character;
    let spec = &character.spec;
    let skin = generate_skin_textures_cached(
        cache,
        &spec.appearance,
        character.eyes,
        spec.phenotype.age,
        spec.seed,
    );
    let eyes = generate_eye_texture(&spec.appearance, 512);
    let hair = generate_hair_textures(&spec.appearance, 512);
    let anatomy = PortraitMeshes::build(character, &pack.mesh, hair_style, equipped.hair_clip_mode)
        .into_meshes();
    let extras = ashlar_people_gltf::ExportExtras {
        skin_textures: Some(&skin),
        eye_texture: Some(&eyes),
        hair_texture: Some(&hair.albedo),
        extra_skinned_meshes: &anatomy,
    };
    Ok(ashlar_people_gltf::export_glb_with_catalog(
        equipped, &extras, catalog,
    )?)
}
