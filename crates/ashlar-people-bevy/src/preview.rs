//! Live interactive preview spawning, procedural Studio HDR cubemap, and real-time XPBD
//! cloth simulation for studio/authoring tools (`people-studio`).
//!
//! Enabled only by the opt-in `preview` feature so games linking `ashlar-people-bevy` never
//! pull `ashlar-people-skin`, `ashlar-people-wardrobe`, or `ashlar-material`.

use std::collections::BTreeMap;

use ashlar_material::bake::{Dither, Encoded, PlaneFormat};
use ashlar_people::{BakedMesh, MaterialBinding};
use ashlar_people_anim as anim;
use ashlar_people_skin::{
    HairTextureSet, IRIS_RADIUS_UV, MaterialSynthCatalog, RgbaImage, SkinTextureSet, make_planes,
};
use ashlar_people_wardrobe::{
    ClothBoneCollider, ClothSimData, ClothSimState, EquippedCharacter, FittedAttachment,
    WorldCapsule, posed_cloth_capsules, rest_cloth_capsules, rest_pose_capsules,
};
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    light::NotShadowCaster,
    mesh::{
        Indices, PrimitiveTopology, VertexAttributeValues,
        morph::{MeshMorphWeights, MorphAttributes},
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    pbr::ExtendedMaterial,
    prelude::*,
    render::render_resource::{
        Extent3d, Face, TextureDimension, TextureFormat, TextureViewDescriptor,
        TextureViewDimension,
    },
};

use crate::{
    AnimatePeople, AshlarPeoplePlugin, AshlarPerson, BoneRestPose, ClothExtension, ClothMaterial,
    EyeExtension, EyeMaterial, HairExtension, HairMaterial, PersonAnimation, PersonRig,
    SkinExtension, SkinMaterial, known_bone_name,
};

/// Alpha cutoff used for hair cards and eyelashes.
pub const CUTOUT_ALPHA: f32 = ashlar_material::mips::COVERAGE_CUTOFF;

/// How a preview texture repeats along each UV axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextureWrap {
    /// Repeat along U.
    pub repeat_u: bool,
    /// Repeat along V.
    pub repeat_v: bool,
}

impl TextureWrap {
    /// Clamp on both axes.
    pub const CLAMP: Self = Self {
        repeat_u: false,
        repeat_v: false,
    };
    /// Repeat around the head or limb, clamp along its length.
    pub const REPEAT_U: Self = Self {
        repeat_u: true,
        repeat_v: false,
    };
}

/// Global ambient breeze driving real-time simulated cloaks, skirts, and tabards.
#[derive(Resource, Clone, Copy, Debug)]
pub struct ClothWind {
    /// Mean wind acceleration vector in world metres/s².
    pub velocity: Vec3,
}

impl Default for ClothWind {
    fn default() -> Self {
        Self {
            velocity: Vec3::new(0.85, 0.0, -1.65),
        }
    }
}

/// Shared resource holding the procedural Studio Softbox HDR cubemap (`Rgba16Float`).
#[derive(Resource, Clone, Debug)]
pub struct StudioEnvironmentMap {
    /// Handle to the 6-face HDR cubemap image.
    pub cubemap: Handle<Image>,
}

/// Live preview plugin adding [`AshlarPeoplePlugin`], [`ClothWind`], [`StudioEnvironmentMap`],
/// and real-time XPBD cloth simulation.
#[derive(Default)]
pub struct AshlarPeoplePreviewPlugin;

/// Backwards-compatible alias for [`AshlarPeoplePreviewPlugin`].
pub type AshlarPeopleWorkshopPlugin = AshlarPeoplePreviewPlugin;

impl Plugin for AshlarPeoplePreviewPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<AshlarPeoplePlugin>() {
            app.add_plugins(AshlarPeoplePlugin);
        }
        app.init_resource::<ClothWind>()
            .add_systems(PreStartup, init_shared_render_resources)
            .add_systems(Update, step_simulated_cloth.after(AnimatePeople));
    }
}

fn init_shared_render_resources(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let studio_cube = generate_studio_hdr_cubemap(256);
    let cubemap = images.add(studio_cube);
    commands.insert_resource(StudioEnvironmentMap { cubemap });
}

/// Direction from the subject to the key softbox in [`generate_studio_hdr_cubemap`].
pub const STUDIO_KEY_DIRECTION: Vec3 = Vec3::new(0.55, 0.52, 0.66);
/// Direction from the subject to the fill panel in [`generate_studio_hdr_cubemap`].
pub const STUDIO_FILL_DIRECTION: Vec3 = Vec3::new(-0.77, 0.11, 0.63);
/// Direction from the subject to the rim strip in [`generate_studio_hdr_cubemap`].
pub const STUDIO_RIM_DIRECTION: Vec3 = Vec3::new(-0.30, 0.58, -0.84);

const MOUTH_INTERIOR_LIGHT: f32 = 0.5;
const MOUTH_DEPTH_M: f32 = 0.012;
const MOUTH_WALLS: [f32; 3] = [1.0, 0.6, 0.55];

fn mouth_shade(part: &BakedMesh, front: f32) -> Vec<[f32; 4]> {
    part.positions
        .iter()
        .zip(&part.normals)
        .map(|(p, n)| {
            let deep = (front - p.z).max(0.0);
            let lit = ((-deep / MOUTH_DEPTH_M).exp() * (0.6 + 0.4 * n.z.max(0.0))).clamp(0.04, 1.0);
            let warm = 0.4 + 0.6 * (1.0 - lit);
            let [r, g, b] = MOUTH_WALLS.map(|wall| lit * (1.0 + (wall - 1.0) * warm));
            [r, g, b, 1.0]
        })
        .collect()
}

fn softbox(dir: Vec3, toward: Vec3, half_size: Vec2, radiance: Vec3) -> Vec3 {
    let toward = toward.normalize();
    let facing = dir.dot(toward);
    if facing <= 0.05 {
        return Vec3::ZERO;
    }
    let right = Vec3::Y.cross(toward).normalize();
    let up = toward.cross(right);
    let on_panel = Vec2::new(dir.dot(right), dir.dot(up)) / facing;
    let edge = |d: f32, half: f32| 1.0 - ((d.abs() - half * 0.8) / (half * 0.2)).clamp(0.0, 1.0);
    let cover = edge(on_panel.x, half_size.x) * edge(on_panel.y, half_size.y);
    radiance * cover * cover * (3.0 - 2.0 * cover)
}

/// Synthesize a `face_size × face_size × 6` `Rgba16Float` studio environment cubemap.
#[allow(clippy::many_single_char_names)]
#[must_use]
pub fn generate_studio_hdr_cubemap(face_size: u32) -> Image {
    let n = face_size as usize;
    let mut bytes = Vec::with_capacity(n * n * 6 * 8);
    for face in 0..6u32 {
        for py in 0..n {
            let v = ((py as f32 + 0.5) / (n as f32)) * 2.0 - 1.0;
            for px in 0..n {
                let u = ((px as f32 + 0.5) / (n as f32)) * 2.0 - 1.0;
                let dir = match face {
                    0 => Vec3::new(1.0, -v, -u),
                    1 => Vec3::new(-1.0, -v, u),
                    2 => Vec3::new(u, 1.0, v),
                    3 => Vec3::new(u, -1.0, -v),
                    4 => Vec3::new(u, -v, 1.0),
                    _ => Vec3::new(-u, -v, -1.0),
                }
                .normalize();
                let up_t = (dir.y * 0.5 + 0.5).clamp(0.0, 1.0);
                let mut rad = Vec3::new(0.035, 0.035, 0.04).lerp(Vec3::new(0.16, 0.17, 0.19), up_t);
                rad += softbox(
                    dir,
                    STUDIO_KEY_DIRECTION,
                    Vec2::new(0.20, 0.26),
                    Vec3::new(22.0, 20.6, 18.6),
                );
                rad += softbox(
                    dir,
                    STUDIO_FILL_DIRECTION,
                    Vec2::new(0.42, 0.50),
                    Vec3::new(1.5, 1.6, 1.8),
                );
                rad += softbox(
                    dir,
                    STUDIO_RIM_DIRECTION,
                    Vec2::new(0.10, 0.34),
                    Vec3::new(12.0, 11.0, 9.8),
                );
                bytes.extend_from_slice(&f32_to_f16(rad.x).to_le_bytes());
                bytes.extend_from_slice(&f32_to_f16(rad.y).to_le_bytes());
                bytes.extend_from_slice(&f32_to_f16(rad.z).to_le_bytes());
                bytes.extend_from_slice(&f32_to_f16(1.0).to_le_bytes());
            }
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: face_size,
            height: face_size,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    image
}

fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    let frac = bits & 0x007F_FFFF;
    if exp <= 0 {
        sign
    } else if exp >= 31 {
        sign | 0x7BFF
    } else {
        sign | ((exp as u16) << 10) | ((frac >> 13) as u16)
    }
}

/// Handle bundle returned by preview spawn helpers.
#[derive(Debug)]
pub struct SpawnedCharacter {
    /// Root entity of the spawned character hierarchy.
    pub root: Entity,
    /// Joint entities in skeleton bone order.
    pub joints: Vec<Entity>,
    /// Entity holding [`MeshMorphWeights`], if the mesh has morph targets.
    pub morph_entity: Option<Entity>,
}

/// Per-character skeleton & collider rig driving live XPBD cloth simulation.
#[derive(Component, Debug)]
pub struct CharacterClothRig {
    bone_entities: Vec<Entity>,
    bone_parents: Vec<Option<u16>>,
    inverse_bind_matrices: Vec<Mat4>,
    cloth_colliders: Vec<ClothBoneCollider>,
}

/// Live real-time XPBD cloth simulation component attached to flowing garments.
#[derive(Component, Debug)]
pub struct SimulatedCloth {
    /// Character root entity owning the animated skeleton & [`CharacterClothRig`].
    pub character_root: Entity,
    /// Mesh asset handle updated in-place each frame with simulated vertices & normals.
    pub mesh_handle: Handle<Mesh>,
    /// Immutable cloth constraints, skinning weights, and pin mask.
    pub data: ClothSimData,
    /// Mutable Verlet positions, normals, and elapsed simulation phase.
    pub state: ClothSimState,
}

/// Mutable Bevy asset stores bundled for [`spawn_equipped_character_styled`].
pub struct CharacterMaterialStores<'a> {
    /// Mesh asset store.
    pub meshes: &'a mut Assets<Mesh>,
    /// Image asset store.
    pub images: &'a mut Assets<Image>,
    /// Standard PBR material store.
    pub standard: &'a mut Assets<StandardMaterial>,
    /// WESL Skin SSS material store.
    pub skin: &'a mut Assets<SkinMaterial>,
    /// WESL Kajiya-Kay Hair material store.
    pub hair: &'a mut Assets<HairMaterial>,
    /// WESL Corneal-Parallax Eye material store.
    pub eye: &'a mut Assets<EyeMaterial>,
    /// WESL Woven/Velvet Cloth Sheen material store.
    pub cloth: &'a mut Assets<ClothMaterial>,
    /// Inverse bindpose asset store.
    pub inverse_bindposes: &'a mut Assets<SkinnedMeshInverseBindposes>,
}

/// Optional procedural skin, eye, eyelash, hair, and woven garment assets for live preview.
#[derive(Default)]
pub struct CharacterRenderAssets<'a> {
    /// Procedural biophysical skin textures.
    pub skin_textures: Option<&'a SkinTextureSet>,
    /// Dissolve hair-card edges with hashed alpha instead of a hard cutoff.
    pub soft_hair_edges: bool,
    /// Side of each garment's maps in pixels. Zero means 1024.
    pub garment_map_size: u32,
    /// Simulate skirts and cloaks on the CPU each frame.
    pub simulate_cloth: bool,
    /// Use only [`StandardMaterial`].
    pub standard_materials_only: bool,
    /// Procedural eye iris/sclera texture.
    pub eye_texture: Option<&'a RgbaImage>,
    /// Procedural eye mesh.
    pub eye_mesh: Option<&'a BakedMesh>,
    /// Procedural feathered eyelash RGBA texture.
    pub eyelash_texture: Option<&'a RgbaImage>,
    /// Procedural 3D curved eyelash mesh.
    pub eyelash_mesh: Option<&'a BakedMesh>,
    /// Procedural wet tear meniscus mesh.
    pub tear_meniscus_mesh: Option<&'a BakedMesh>,
    /// Procedural eyebrow RGBA texture.
    pub eyebrow_texture: Option<&'a RgbaImage>,
    /// Procedural eyebrow mesh.
    pub eyebrow_mesh: Option<&'a BakedMesh>,
    /// Procedural base hair volume textures.
    pub hair_textures: Option<&'a HairTextureSet>,
    /// Procedural base hair volume mesh.
    pub hair_mesh: Option<&'a BakedMesh>,
    /// Procedural hair-card ribbon atlas.
    pub hair_card_textures: Option<&'a HairTextureSet>,
    /// Procedural hair-card ribbons mesh.
    pub hair_cards_mesh: Option<&'a BakedMesh>,
    /// Procedural beard textures.
    pub beard_textures: Option<&'a HairTextureSet>,
    /// Procedural beard mesh.
    pub beard_mesh: Option<&'a BakedMesh>,
    /// Procedural beard-card atlas.
    pub beard_card_textures: Option<&'a HairTextureSet>,
    /// Procedural beard-card mesh.
    pub beard_cards_mesh: Option<&'a BakedMesh>,
    /// Optional custom procedural material catalog for equipment.
    pub material_catalog: Option<&'a MaterialSynthCatalog>,
}

/// Trilinear, 16× anisotropic sampler for a preview map.
#[must_use]
pub fn filtered_sampler(wrap: TextureWrap) -> ImageSampler {
    let address = |repeat| {
        if repeat {
            ImageAddressMode::Repeat
        } else {
            ImageAddressMode::ClampToEdge
        }
    };
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: address(wrap.repeat_u),
        address_mode_v: address(wrap.repeat_v),
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 16,
        ..default()
    })
}

fn encoded_to_bevy_image(encoded: &Encoded, resolution: u32, wrap: TextureWrap) -> Image {
    let total: usize = encoded.mips.iter().map(Vec::len).sum();
    let mut data = Vec::with_capacity(total);
    for mip in &encoded.mips {
        data.extend_from_slice(mip);
    }
    let format = match encoded.format {
        PlaneFormat::Rgba8Srgb => TextureFormat::Rgba8UnormSrgb,
        _ => TextureFormat::Rgba8Unorm,
    };
    let mut image = Image::new(
        Extent3d {
            width: resolution,
            height: resolution,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        encoded.mips[0].clone(),
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = u32::try_from(encoded.mips.len()).unwrap_or(1);
    image.data = Some(data);
    image.sampler = filtered_sampler(wrap);
    image
}

fn srgb_u8_to_linear(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let enc = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (enc * 255.0 + 0.5) as u8
}

/// Convert an [`RgbaImage`] into a Bevy [`Image`] with mipmaps computed via `ashlar-material`.
#[allow(
    clippy::too_many_lines,
    reason = "handles both square ashlar-material mips and rectangular cutout/normal chains"
)]
fn rgba_mips_to_bevy(src: &RgbaImage, cutout: bool, normal: bool, wrap: TextureWrap) -> Image {
    if src.width != src.height {
        // Rectangular map (e.g. eyebrows): plain linear-light box chain.
        let mut w = src.width as usize;
        let mut h = src.height as usize;
        let mut cur: Vec<[f32; 4]> = src
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| {
                let c = |b: u8| {
                    if src.is_srgb {
                        srgb_u8_to_linear(b)
                    } else {
                        f32::from(b) / 255.0
                    }
                };
                [c(px[0]), c(px[1]), c(px[2]), f32::from(px[3]) / 255.0]
            })
            .collect();
        let mut data = src.data.clone();
        let mut mip_levels = 1u32;
        while w > 1 || h > 1 {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let mut next = Vec::with_capacity(nw * nh);
            for y in 0..nh {
                for x in 0..nw {
                    let mut acc = [0.0_f32; 4];
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let p = cur[(y * 2 + dy).min(h - 1) * w + (x * 2 + dx).min(w - 1)];
                        for c in 0..4 {
                            acc[c] += p[c] * 0.25;
                        }
                    }
                    for &v in acc.iter().take(3) {
                        data.push(if src.is_srgb {
                            linear_to_srgb_u8(v)
                        } else {
                            (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                        });
                    }
                    data.push((acc[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                    next.push(acc);
                }
            }
            cur = next;
            w = nw;
            h = nh;
            mip_levels += 1;
        }
        let mut image = Image::new(
            Extent3d {
                width: src.width,
                height: src.height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            src.data.clone(),
            if src.is_srgb {
                TextureFormat::Rgba8UnormSrgb
            } else {
                TextureFormat::Rgba8Unorm
            },
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.mip_level_count = mip_levels;
        image.data = Some(data);
        image.sampler = filtered_sampler(wrap);
        return image;
    }

    let n = (src.width as usize) * (src.height as usize);
    let mut base_color = vec![[1.0_f32; 3]; n];
    let mut normals = vec![[0.0_f32, 0.0, 1.0]; n];
    let mut opacity = cutout.then(|| Vec::with_capacity(n));
    if normal {
        for (dst, px) in normals.iter_mut().zip(src.data.as_chunks::<4>().0) {
            let v = Vec3::new(
                f32::from(px[0]) / 127.5 - 1.0,
                f32::from(px[1]) / 127.5 - 1.0,
                f32::from(px[2]) / 127.5 - 1.0,
            )
            .normalize_or(Vec3::Z);
            *dst = v.to_array();
        }
    } else {
        for (dst, px) in base_color.iter_mut().zip(src.data.as_chunks::<4>().0) {
            *dst = if src.is_srgb {
                [
                    srgb_u8_to_linear(px[0]),
                    srgb_u8_to_linear(px[1]),
                    srgb_u8_to_linear(px[2]),
                ]
            } else {
                [
                    f32::from(px[0]) / 255.0,
                    f32::from(px[1]) / 255.0,
                    f32::from(px[2]) / 255.0,
                ]
            };
            if let Some(op) = &mut opacity {
                op.push(f32::from(px[3]) / 255.0);
            }
        }
    }
    let planes = make_planes(
        src.width,
        0.0,
        base_color,
        normals,
        vec![1.0; n],
        vec![0.5; n],
        vec![0.0; n],
        opacity,
    );
    let set = planes.encode_mips(Dither::Ordered);
    if normal {
        return encoded_to_bevy_image(&set.normal, set.resolution, wrap);
    }
    if cutout || src.data.as_chunks::<4>().0.iter().all(|px| px[3] == 255) {
        let mut enc = set.base_color;
        if !src.is_srgb {
            enc.format = PlaneFormat::Rgba8Unorm;
        }
        return encoded_to_bevy_image(&enc, set.resolution, wrap);
    }
    // Preserve fractional alpha via box-filter for non-cutout alpha maps (e.g. hair cards/beard).
    let mut w = src.width as usize;
    let mut h = src.height as usize;
    let mut alpha_cur: Vec<f32> = src
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| f32::from(px[3]) / 255.0)
        .collect();
    let mut combined = Vec::with_capacity(src.data.len() * 4 / 3 + 16);
    for (lvl, rgb_mip) in set.base_color.mips.iter().enumerate() {
        if lvl > 0 {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let mut next = vec![0.0_f32; nw * nh];
            for y in 0..nh {
                for x in 0..nw {
                    let mut s = 0.0;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        s += alpha_cur[(y * 2 + dy).min(h - 1) * w + (x * 2 + dx).min(w - 1)];
                    }
                    next[y * nw + x] = s * 0.25;
                }
            }
            alpha_cur = next;
            w = nw;
            h = nh;
        }
        for (px, &a) in rgb_mip.as_chunks::<4>().0.iter().zip(&alpha_cur) {
            combined.extend_from_slice(&[
                px[0],
                px[1],
                px[2],
                (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
            ]);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: src.width,
            height: src.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        combined[..src.data.len()].to_vec(),
        if src.is_srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        },
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count =
        u32::try_from(set.base_color.mips.len()).unwrap_or(1);
    image.data = Some(combined);
    image.sampler = filtered_sampler(wrap);
    image
}

/// Convert a [`BakedMesh`] into a skinned Bevy [`Mesh`].
#[must_use]
pub fn baked_mesh_to_bevy(mesh: &BakedMesh) -> Mesh {
    baked_mesh_to_bevy_inner(mesh, true)
}

/// Convert a [`BakedMesh`] into an unskinned Bevy [`Mesh`] (for CPU-deformed [`SimulatedCloth`]).
#[must_use]
pub fn baked_mesh_to_bevy_unskinned(mesh: &BakedMesh) -> Mesh {
    baked_mesh_to_bevy_inner(mesh, false)
}

fn baked_mesh_to_bevy_inner(mesh: &BakedMesh, skinned: bool) -> Mesh {
    let mut bmesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    bmesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        mesh.positions
            .iter()
            .map(Vec3::to_array)
            .collect::<Vec<_>>(),
    );
    bmesh.insert_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        mesh.normals.iter().map(Vec3::to_array).collect::<Vec<_>>(),
    );
    bmesh.insert_attribute(
        Mesh::ATTRIBUTE_TANGENT,
        mesh.tangents.iter().map(Vec4::to_array).collect::<Vec<_>>(),
    );
    bmesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        mesh.uvs.iter().map(Vec2::to_array).collect::<Vec<_>>(),
    );
    bmesh.insert_indices(Indices::U32(mesh.indices.clone()));

    if skinned {
        bmesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(mesh.joint_indices.clone()),
        );
        bmesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, mesh.joint_weights.clone());
        if !mesh.morph_targets.is_empty() {
            let v_count = mesh.positions.len();
            let mut packed = Vec::with_capacity(mesh.morph_targets.len() * v_count);
            let mut names = Vec::with_capacity(mesh.morph_targets.len());
            for mt in &mesh.morph_targets {
                names.push(mt.name.clone());
                for i in 0..v_count {
                    packed.push(MorphAttributes::new(
                        mt.position_deltas[i],
                        mt.normal_deltas[i],
                        Vec3::ZERO,
                    ));
                }
            }
            bmesh.set_morph_targets(packed);
            bmesh.set_morph_target_names(names);
        }
    }
    bmesh
}

/// Convert a rigid [`FittedAttachment`] into a static Bevy [`Mesh`].
#[must_use]
pub fn attachment_mesh_to_bevy(att: &FittedAttachment) -> Mesh {
    let mut bmesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    bmesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        att.positions.iter().map(Vec3::to_array).collect::<Vec<_>>(),
    );
    bmesh.insert_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        att.normals.iter().map(Vec3::to_array).collect::<Vec<_>>(),
    );
    bmesh.insert_attribute(
        Mesh::ATTRIBUTE_TANGENT,
        att.tangents.iter().map(Vec4::to_array).collect::<Vec<_>>(),
    );
    bmesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        att.uvs.iter().map(Vec2::to_array).collect::<Vec<_>>(),
    );
    bmesh.insert_indices(Indices::U32(att.indices.clone()));
    bmesh
}

/// Convert a [`MaterialBinding`] fallback into a Bevy [`StandardMaterial`].
#[must_use]
pub fn material_binding_to_standard(binding: &MaterialBinding) -> StandardMaterial {
    let fb = binding.fallback;
    StandardMaterial {
        base_color: Color::linear_rgba(
            fb.base_color[0],
            fb.base_color[1],
            fb.base_color[2],
            fb.base_color[3],
        ),
        metallic: fb.metallic,
        perceptual_roughness: fb.roughness,
        ior: fb.ior,
        clearcoat: fb.clearcoat,
        clearcoat_perceptual_roughness: fb.clearcoat_roughness,
        ..default()
    }
}

/// Spawn a complete [`EquippedCharacter`] into a Bevy world for live studio preview.
#[allow(clippy::too_many_lines)]
pub fn spawn_equipped_character_styled(
    commands: &mut Commands,
    stores: &mut CharacterMaterialStores<'_>,
    equipped: &EquippedCharacter,
    render_assets: &CharacterRenderAssets<'_>,
    root_transform: Transform,
) -> SpawnedCharacter {
    let bones = &equipped.character.skeleton.bones;
    let ibp_handle = stores
        .inverse_bindposes
        .add(SkinnedMeshInverseBindposes::from(
            equipped.character.skeleton.inverse_bind_matrices(),
        ));

    let root = commands
        .spawn((
            Name::new("AshlarPerson"),
            root_transform,
            Visibility::default(),
            PersonAnimation::default(),
        ))
        .id();

    let mut joint_entities = Vec::with_capacity(bones.len());
    let mut bone_map = BTreeMap::new();
    let rig = anim::Rig::new(&equipped.character.skeleton);
    let relaxed = rig
        .as_ref()
        .map(|rig| anim::stand::relaxed(rig, &anim::Gait::default()));
    if let Some(rig) = rig.clone() {
        commands.entity(root).insert(PersonRig(rig));
    }
    for (index, bone) in bones.iter().enumerate() {
        let local_tf = Transform {
            translation: bone.local_translation,
            rotation: bone.local_rotation,
            scale: Vec3::ONE,
        };
        let rest = BoneRestPose {
            name: known_bone_name(&bone.name),
            translation: bone.local_translation,
            rotation: bone.local_rotation,
            index,
            relaxed: relaxed
                .as_ref()
                .and_then(|pose| pose.rotations.get(index).copied())
                .unwrap_or(Quat::IDENTITY),
            relaxed_offset: match (&rig, &relaxed) {
                (Some(rig), Some(pose)) if rig.pelvis == index => pose.pelvis_offset,
                _ => Vec3::ZERO,
            },
        };
        let ent = commands
            .spawn((
                Name::new(bone.name.clone()),
                local_tf,
                Visibility::default(),
                rest,
            ))
            .id();
        let parent_ent = match bone.parent {
            Some(p) => joint_entities[p as usize],
            None => root,
        };
        commands.entity(parent_ent).add_child(ent);
        bone_map.insert(bone.name.clone(), ent);
        joint_entities.push(ent);
    }

    let mut socket_entities = BTreeMap::new();
    for (&sock_id, solved) in &equipped.character.sockets.sockets {
        if let Some(&bone_ent) = joint_entities.get(solved.parent_bone as usize) {
            let sock_ent = commands
                .spawn((
                    Name::new(sock_id.node_name()),
                    Transform {
                        translation: solved.local_translation,
                        rotation: solved.local_rotation,
                        scale: Vec3::ONE,
                    },
                    Visibility::default(),
                ))
                .id();
            commands.entity(bone_ent).add_child(sock_ent);
            socket_entities.insert(sock_id, sock_ent);
        }
    }

    let body_mesh_handle = stores
        .meshes
        .add(baked_mesh_to_bevy(&equipped.character.body_mesh));
    let morph_count = equipped.character.body_mesh.morph_targets.len();
    let morph_names: Vec<String> = equipped
        .character
        .body_mesh
        .morph_targets
        .iter()
        .map(|m| m.name.clone())
        .collect();

    let mut base_skin_std = if let Some(st) = render_assets.skin_textures {
        let albedo_h = stores.images.add(rgba_mips_to_bevy(
            &st.albedo,
            false,
            false,
            TextureWrap::CLAMP,
        ));
        let normal_h = stores.images.add(rgba_mips_to_bevy(
            &st.normal,
            false,
            true,
            TextureWrap::CLAMP,
        ));
        let orm_h = stores
            .images
            .add(rgba_mips_to_bevy(&st.orm, false, false, TextureWrap::CLAMP));
        StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: Some(albedo_h),
            normal_map_texture: Some(normal_h),
            metallic_roughness_texture: Some(orm_h.clone()),
            occlusion_texture: Some(orm_h),
            metallic: 0.0,
            perceptual_roughness: 1.0,
            ior: 1.4,
            ..default()
        }
    } else {
        material_binding_to_standard(&equipped.character.body_mesh.material)
    };
    if !render_assets.standard_materials_only {
        base_skin_std.reflectance = 0.36;
        base_skin_std.clearcoat = 0.11;
        base_skin_std.clearcoat_perceptual_roughness = 0.38;
        base_skin_std.diffuse_transmission = 0.18;
        base_skin_std.thickness = 0.012;
    }

    let body_ent = if render_assets.standard_materials_only {
        let std_mat_h = stores.standard.add(base_skin_std);
        let mut cmd = commands.spawn((
            Name::new("human_body"),
            Mesh3d(body_mesh_handle),
            MeshMaterial3d(std_mat_h),
            SkinnedMesh {
                inverse_bindposes: ibp_handle.clone(),
                joints: joint_entities.clone(),
            },
            Transform::IDENTITY,
        ));
        if morph_count > 0 {
            cmd.insert(MeshMorphWeights::Value {
                weights: vec![0.0; morph_count],
            });
        }
        cmd.id()
    } else {
        let skin_mat_h = stores.skin.add(ExtendedMaterial {
            base: base_skin_std,
            extension: SkinExtension::new(Vec4::new(
                equipped.character.spec.appearance.melanin,
                0.8,
                0.6,
                1.0,
            )),
        });
        let mut cmd = commands.spawn((
            Name::new("human_body"),
            Mesh3d(body_mesh_handle),
            MeshMaterial3d(skin_mat_h),
            SkinnedMesh {
                inverse_bindposes: ibp_handle.clone(),
                joints: joint_entities.clone(),
            },
            Transform::IDENTITY,
        ));
        if morph_count > 0 {
            cmd.insert(MeshMorphWeights::Value {
                weights: vec![0.0; morph_count],
            });
        }
        cmd.id()
    };
    commands.entity(root).add_child(body_ent);

    // Mouth interior meshes
    let mut shaped_parts = Vec::new();
    let mouth_front = equipped
        .character
        .aux_meshes
        .iter()
        .flat_map(|aux| &aux.positions)
        .map(|p| p.z)
        .fold(f32::NEG_INFINITY, f32::max);
    for aux in &equipped.character.aux_meshes {
        if aux.positions.is_empty() || aux.indices.is_empty() {
            continue;
        }
        let mut mouth_mesh = baked_mesh_to_bevy(aux);
        mouth_mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, mouth_shade(aux, mouth_front));
        let mesh_h = stores.meshes.add(mouth_mesh);
        let mut mouth_material = material_binding_to_standard(&aux.material);
        let lit = mouth_material.base_color.to_linear() * MOUTH_INTERIOR_LIGHT;
        mouth_material.base_color = Color::LinearRgba(lit.with_alpha(1.0));
        mouth_material.clearcoat = 0.0;
        mouth_material.reflectance = 0.15;
        let mat_h = stores.standard.add(mouth_material);
        let ent = commands
            .spawn((
                Name::new(aux.name.clone()),
                Mesh3d(mesh_h),
                MeshMaterial3d(mat_h),
                SkinnedMesh {
                    inverse_bindposes: ibp_handle.clone(),
                    joints: joint_entities.clone(),
                },
                Transform::IDENTITY,
            ))
            .id();
        if !aux.morph_targets.is_empty() {
            commands.entity(ent).insert(MeshMorphWeights::Value {
                weights: vec![0.0; aux.morph_targets.len()],
            });
            shaped_parts.push((
                ent,
                aux.morph_targets.iter().map(|t| t.name.clone()).collect(),
            ));
        }
        commands.entity(root).add_child(ent);
    }

    // Eyes
    if let Some(eye_mesh) = render_assets.eye_mesh {
        let eye_mesh_h = stores.meshes.add(baked_mesh_to_bevy(eye_mesh));
        let eye_base = if let Some(et) = render_assets.eye_texture {
            let tex_h = stores
                .images
                .add(rgba_mips_to_bevy(et, false, false, TextureWrap::CLAMP));
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(tex_h),
                metallic: 0.0,
                perceptual_roughness: 0.04,
                ior: 1.336,
                clearcoat: 1.0,
                clearcoat_perceptual_roughness: 0.015,
                ..default()
            }
        } else {
            material_binding_to_standard(&eye_mesh.material)
        };
        let eye_mat_h = stores.eye.add(ExtendedMaterial {
            base: eye_base,
            extension: EyeExtension::new(Vec4::new(0.009, IRIS_RADIUS_UV, 0.0, 0.0)),
        });
        let ent = commands
            .spawn((
                Name::new("human_eyes"),
                Mesh3d(eye_mesh_h),
                MeshMaterial3d(eye_mat_h),
                SkinnedMesh {
                    inverse_bindposes: ibp_handle.clone(),
                    joints: joint_entities.clone(),
                },
                Transform::IDENTITY,
            ))
            .id();
        commands.entity(root).add_child(ent);
    }

    // Eyelashes
    let mut eyelash_entity = None;
    if let Some(lash_mesh) = render_assets.eyelash_mesh {
        let lash_mesh_h = stores.meshes.add(baked_mesh_to_bevy(lash_mesh));
        let lash_mat = if let Some(lt) = render_assets.eyelash_texture {
            let tex_h = stores
                .images
                .add(rgba_mips_to_bevy(lt, true, false, TextureWrap::CLAMP));
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(tex_h),
                alpha_mode: AlphaMode::Mask(CUTOUT_ALPHA),
                double_sided: true,
                cull_mode: None,
                metallic: 0.0,
                perceptual_roughness: 0.58,
                ..default()
            }
        } else {
            material_binding_to_standard(&lash_mesh.material)
        };
        let lash_mat_h = stores.standard.add(lash_mat);
        let lash_morph_count = lash_mesh.morph_targets.len();
        let mut cmd = commands.spawn((
            Name::new("human_eyelashes"),
            NotShadowCaster,
            Mesh3d(lash_mesh_h),
            MeshMaterial3d(lash_mat_h),
            SkinnedMesh {
                inverse_bindposes: ibp_handle.clone(),
                joints: joint_entities.clone(),
            },
            Transform::IDENTITY,
        ));
        if lash_morph_count > 0 {
            cmd.insert(MeshMorphWeights::Value {
                weights: vec![0.0; lash_morph_count],
            });
        }
        let ent = cmd.id();
        commands.entity(root).add_child(ent);
        eyelash_entity = Some(ent);
    }

    // Tear meniscus
    if let Some(tear_mesh) = render_assets.tear_meniscus_mesh {
        let tear_mesh_h = stores.meshes.add(baked_mesh_to_bevy(tear_mesh));
        let tear_mat_h = stores.standard.add(StandardMaterial {
            base_color: Color::srgba(0.62, 0.28, 0.29, 0.65),
            alpha_mode: AlphaMode::Blend,
            metallic: 0.0,
            perceptual_roughness: 0.03,
            ior: 1.336,
            clearcoat: 1.0,
            clearcoat_perceptual_roughness: 0.015,
            ..default()
        });
        let ent = commands
            .spawn((
                Name::new("human_tear_meniscus"),
                NotShadowCaster,
                Mesh3d(tear_mesh_h),
                MeshMaterial3d(tear_mat_h),
                SkinnedMesh {
                    inverse_bindposes: ibp_handle.clone(),
                    joints: joint_entities.clone(),
                },
                Transform::IDENTITY,
            ))
            .id();
        commands.entity(root).add_child(ent);
    }

    // Eyebrows
    if let Some(brow_mesh) = render_assets.eyebrow_mesh {
        let brow_mesh_h = stores.meshes.add(baked_mesh_to_bevy(brow_mesh));
        let brow_mat = if let Some(bt) = render_assets.eyebrow_texture {
            let tex_h = stores
                .images
                .add(rgba_mips_to_bevy(bt, false, false, TextureWrap::CLAMP));
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(tex_h),
                alpha_mode: AlphaMode::Blend,
                double_sided: true,
                cull_mode: None,
                metallic: 0.0,
                perceptual_roughness: 0.62,
                depth_bias: 2.0,
                ..default()
            }
        } else {
            material_binding_to_standard(&brow_mesh.material)
        };
        let brow_mat_h = stores.standard.add(brow_mat);
        let mut cmd = commands.spawn((
            Name::new("human_eyebrows"),
            NotShadowCaster,
            Mesh3d(brow_mesh_h),
            MeshMaterial3d(brow_mat_h),
            SkinnedMesh {
                inverse_bindposes: ibp_handle.clone(),
                joints: joint_entities.clone(),
            },
            Transform::IDENTITY,
        ));
        if brow_mesh.morph_targets.is_empty() {
            let ent = cmd.id();
            commands.entity(root).add_child(ent);
        } else {
            cmd.insert(MeshMorphWeights::Value {
                weights: vec![0.0; brow_mesh.morph_targets.len()],
            });
            let ent = cmd.id();
            shaped_parts.push((
                ent,
                brow_mesh
                    .morph_targets
                    .iter()
                    .map(|t| t.name.clone())
                    .collect(),
            ));
            commands.entity(root).add_child(ent);
        }
    }

    let raw_hair = Vec3::from_array(equipped.character.spec.appearance.hair_color)
        .clamp(Vec3::splat(0.02), Vec3::splat(0.95));
    let hair_lin = Vec3::new(
        raw_hair.x.powf(2.15),
        raw_hair.y.powf(2.15),
        raw_hair.z.powf(2.15),
    );
    let tinted = (hair_lin * 3.0 + Vec3::splat(0.25)).min(Vec3::ONE);
    let hair_specular = Color::linear_rgb(tinted.x, tinted.y, tinted.z);
    let soft_edges = f32::from(u8::from(render_assets.soft_hair_edges));
    let card_cutout = !render_assets.soft_hair_edges;

    // Sculpted hair shell
    if let Some(hair_mesh) = render_assets.hair_mesh {
        let hair_mesh_h = stores.meshes.add(baked_mesh_to_bevy(hair_mesh));
        let mut hair_std = if let Some(ht) = render_assets.hair_textures {
            let alb = rgba_mips_to_bevy(&ht.albedo, false, false, TextureWrap::REPEAT_U);
            let norm = rgba_mips_to_bevy(&ht.normal, false, true, TextureWrap::REPEAT_U);
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(stores.images.add(alb)),
                normal_map_texture: Some(stores.images.add(norm)),
                metallic: 0.0,
                perceptual_roughness: 0.5,
                ..default()
            }
        } else {
            material_binding_to_standard(&hair_mesh.material)
        };
        hair_std.reflectance = 0.4;
        hair_std.specular_tint = hair_specular;
        hair_std.anisotropy_strength = 0.8;
        let hair_mat_h = stores.hair.add(ExtendedMaterial {
            base: hair_std,
            extension: HairExtension::new(
                Vec4::new(0.8, 0.5, 0.5, 0.4),
                hair_lin.extend(soft_edges),
            ),
        });
        let ent = commands
            .spawn((
                Name::new("human_hair"),
                Mesh3d(hair_mesh_h),
                MeshMaterial3d(hair_mat_h),
                SkinnedMesh {
                    inverse_bindposes: ibp_handle.clone(),
                    joints: joint_entities.clone(),
                },
                Transform::IDENTITY,
            ))
            .id();
        commands.entity(root).add_child(ent);
    }

    // Hair cards
    if let Some(cards_mesh) = render_assets.hair_cards_mesh {
        let cards_mesh_h = stores.meshes.add(baked_mesh_to_bevy(cards_mesh));
        let mut cards_std = if let Some(ht) = render_assets.hair_card_textures {
            let alb_h = stores.images.add(rgba_mips_to_bevy(
                &ht.albedo,
                card_cutout,
                false,
                TextureWrap::CLAMP,
            ));
            let norm_h = stores.images.add(rgba_mips_to_bevy(
                &ht.normal,
                false,
                true,
                TextureWrap::CLAMP,
            ));
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(alb_h),
                normal_map_texture: Some(norm_h),
                alpha_mode: AlphaMode::Mask(CUTOUT_ALPHA),
                double_sided: true,
                cull_mode: None,
                metallic: 0.0,
                perceptual_roughness: 0.58,
                ..default()
            }
        } else {
            material_binding_to_standard(&cards_mesh.material)
        };
        cards_std.reflectance = 0.4;
        cards_std.specular_tint = hair_specular;
        cards_std.anisotropy_strength = 0.85;
        let cards_mat_h = stores.hair.add(ExtendedMaterial {
            base: cards_std,
            extension: HairExtension::new(
                Vec4::new(0.85, 0.7, 0.45, 0.8),
                hair_lin.extend(soft_edges),
            ),
        });
        let ent = commands
            .spawn((
                Name::new("human_hair_cards"),
                Mesh3d(cards_mesh_h),
                MeshMaterial3d(cards_mat_h),
                SkinnedMesh {
                    inverse_bindposes: ibp_handle.clone(),
                    joints: joint_entities.clone(),
                },
                Transform::IDENTITY,
            ))
            .id();
        commands.entity(root).add_child(ent);
    }

    // Beard
    if let Some(beard_mesh) = render_assets.beard_mesh {
        let beard_mesh_h = stores.meshes.add(baked_mesh_to_bevy(beard_mesh));
        let mut beard_std =
            if let Some(bt) = render_assets.beard_textures.or(render_assets.hair_textures) {
                let alb = rgba_mips_to_bevy(&bt.albedo, false, false, TextureWrap::REPEAT_U);
                let norm = rgba_mips_to_bevy(&bt.normal, false, true, TextureWrap::REPEAT_U);
                StandardMaterial {
                    base_color: Color::WHITE,
                    base_color_texture: Some(stores.images.add(alb)),
                    normal_map_texture: Some(stores.images.add(norm)),
                    alpha_mode: AlphaMode::Blend,
                    metallic: 0.0,
                    perceptual_roughness: 0.72,
                    ..default()
                }
            } else {
                material_binding_to_standard(&beard_mesh.material)
            };
        beard_std.reflectance = 0.3;
        beard_std.specular_tint = hair_specular;
        beard_std.anisotropy_strength = 0.5;
        let beard_mat_h = stores.hair.add(ExtendedMaterial {
            base: beard_std,
            extension: HairExtension::new(
                Vec4::new(0.5, 0.4, 0.3, 0.2),
                hair_lin.extend(soft_edges),
            ),
        });
        let mut cmd = commands.spawn((
            Name::new("human_beard"),
            Mesh3d(beard_mesh_h),
            MeshMaterial3d(beard_mat_h),
            SkinnedMesh {
                inverse_bindposes: ibp_handle.clone(),
                joints: joint_entities.clone(),
            },
            Transform::IDENTITY,
        ));
        if beard_mesh.morph_targets.is_empty() {
            let ent = cmd.id();
            commands.entity(root).add_child(ent);
        } else {
            cmd.insert(MeshMorphWeights::Value {
                weights: vec![0.0; beard_mesh.morph_targets.len()],
            });
            let ent = cmd.id();
            shaped_parts.push((
                ent,
                beard_mesh
                    .morph_targets
                    .iter()
                    .map(|t| t.name.clone())
                    .collect(),
            ));
            commands.entity(root).add_child(ent);
        }
    }

    // Beard cards
    if let Some(bc_mesh) = render_assets.beard_cards_mesh {
        let bc_mesh_h = stores.meshes.add(baked_mesh_to_bevy(bc_mesh));
        let mut bc_std = if let Some(ht) = render_assets
            .beard_card_textures
            .or(render_assets.hair_card_textures)
        {
            let alb_h = stores.images.add(rgba_mips_to_bevy(
                &ht.albedo,
                card_cutout,
                false,
                TextureWrap::CLAMP,
            ));
            let norm_h = stores.images.add(rgba_mips_to_bevy(
                &ht.normal,
                false,
                true,
                TextureWrap::CLAMP,
            ));
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(alb_h),
                normal_map_texture: Some(norm_h),
                alpha_mode: AlphaMode::Mask(CUTOUT_ALPHA),
                double_sided: true,
                cull_mode: None,
                metallic: 0.0,
                perceptual_roughness: 0.74,
                ..default()
            }
        } else {
            material_binding_to_standard(&bc_mesh.material)
        };
        if render_assets.soft_hair_edges {
            bc_std.base_color = Color::WHITE.with_alpha(0.6);
        }
        bc_std.reflectance = 0.3;
        bc_std.specular_tint = hair_specular;
        bc_std.anisotropy_strength = 0.6;
        let bc_mat_h = stores.hair.add(ExtendedMaterial {
            base: bc_std,
            extension: HairExtension::new(
                Vec4::new(0.6, 0.6, 0.3, 0.4),
                hair_lin.extend(soft_edges),
            ),
        });
        let mut cmd = commands.spawn((
            Name::new("human_beard_cards"),
            NotShadowCaster,
            Mesh3d(bc_mesh_h),
            MeshMaterial3d(bc_mat_h),
            SkinnedMesh {
                inverse_bindposes: ibp_handle.clone(),
                joints: joint_entities.clone(),
            },
            Transform::IDENTITY,
        ));
        if bc_mesh.morph_targets.is_empty() {
            let ent = cmd.id();
            commands.entity(root).add_child(ent);
        } else {
            cmd.insert(MeshMorphWeights::Value {
                weights: vec![0.0; bc_mesh.morph_targets.len()],
            });
            let ent = cmd.id();
            shaped_parts.push((
                ent,
                bc_mesh
                    .morph_targets
                    .iter()
                    .map(|t| t.name.clone())
                    .collect(),
            ));
            commands.entity(root).add_child(ent);
        }
    }

    // Skinned & simulated equipment backed by `ashlar-material`
    let default_catalog = MaterialSynthCatalog::with_builtins();
    let catalog = render_assets.material_catalog.unwrap_or(&default_catalog);
    let rest_caps = if equipped.cloth_colliders.is_empty() {
        rest_pose_capsules(&equipped.character.colliders)
    } else {
        rest_cloth_capsules(&equipped.cloth_colliders)
    };

    let mut material_cache: Vec<(MaterialBinding, u32, StandardMaterial, f32)> = Vec::new();
    let mut bake_equipment = |binding: &MaterialBinding, size, images: &mut Assets<Image>| {
        if let Some((_, _, material, sheen)) = material_cache
            .iter()
            .find(|(key, resolution, _, _)| key == binding && *resolution == size)
        {
            return (material.clone(), *sheen);
        }
        let (planes, sheen) = catalog.synthesize_planes(binding, size);
        let set = planes.encode_mips(Dither::Ordered);
        let res = set.resolution;
        let wrap = TextureWrap {
            repeat_u: true,
            repeat_v: binding.repeats_v(),
        };
        let alb = images.add(encoded_to_bevy_image(&set.base_color, res, wrap));
        let norm = images.add(encoded_to_bevy_image(&set.normal, res, wrap));
        let orm = images.add(encoded_to_bevy_image(&set.orm, res, wrap));
        let material = StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: Some(alb),
            normal_map_texture: Some(norm),
            metallic_roughness_texture: Some(orm.clone()),
            occlusion_texture: Some(orm),
            metallic: 1.0,
            perceptual_roughness: 1.0,
            double_sided: binding.is_double_sided(),
            cull_mode: (!binding.is_double_sided()).then_some(Face::Back),
            ..material_binding_to_standard(binding)
        };
        material_cache.push((binding.clone(), size, material.clone(), sheen));
        (material, sheen)
    };

    let garment_size = match render_assets.garment_map_size {
        0 => 1024,
        size => size,
    };
    for eq in &equipped.skinned_equipment {
        if eq.positions.is_empty() || eq.indices.is_empty() {
            continue;
        }
        let cloth_opt = equipped
            .simulated_cloth
            .iter()
            .find(|c| render_assets.simulate_cloth && c.mesh_name == eq.name)
            .cloned();

        let (bmesh, sim_bundle) = if let Some(cloth_data) = cloth_opt {
            let mut state = ClothSimState::new(&cloth_data);
            state.settle_offline(&cloth_data, &rest_caps, Vec3::new(0.85, 0.0, -1.65), 20);
            let mut settled = eq.clone();
            settled.positions.copy_from_slice(&state.positions);
            settled.normals.copy_from_slice(&state.normals);
            (
                baked_mesh_to_bevy_unskinned(&settled),
                Some((cloth_data, state)),
            )
        } else {
            (baked_mesh_to_bevy(eq), None)
        };
        let mesh_h = stores.meshes.add(bmesh);
        let (std_mat, sheen) = bake_equipment(&eq.material, garment_size, stores.images);
        let ent = if sheen > 0.05 && !render_assets.standard_materials_only {
            let cloth_mat_h = stores.cloth.add(ExtendedMaterial {
                base: std_mat,
                extension: ClothExtension::new(Vec4::new(sheen, 0.0, 0.0, 0.0)),
            });
            let mut cmd = commands.spawn((
                Name::new(eq.name.clone()),
                Mesh3d(mesh_h.clone()),
                MeshMaterial3d(cloth_mat_h),
                Transform::IDENTITY,
            ));
            if let Some((cloth_data, state)) = sim_bundle {
                cmd.insert((
                    SimulatedCloth {
                        character_root: root,
                        mesh_handle: mesh_h,
                        data: cloth_data,
                        state,
                    },
                    NoFrustumCulling,
                ));
            } else {
                cmd.insert(SkinnedMesh {
                    inverse_bindposes: ibp_handle.clone(),
                    joints: joint_entities.clone(),
                });
            }
            cmd.id()
        } else {
            let mat_h = stores.standard.add(std_mat);
            let mut cmd = commands.spawn((
                Name::new(eq.name.clone()),
                Mesh3d(mesh_h.clone()),
                MeshMaterial3d(mat_h),
                Transform::IDENTITY,
            ));
            if let Some((cloth_data, state)) = sim_bundle {
                cmd.insert((
                    SimulatedCloth {
                        character_root: root,
                        mesh_handle: mesh_h,
                        data: cloth_data,
                        state,
                    },
                    NoFrustumCulling,
                ));
            } else {
                cmd.insert(SkinnedMesh {
                    inverse_bindposes: ibp_handle.clone(),
                    joints: joint_entities.clone(),
                });
            }
            cmd.id()
        };
        commands.entity(root).add_child(ent);
    }

    // Rigid socket attachments
    for att in &equipped.rigid_attachments {
        let mesh_h = stores.meshes.add(attachment_mesh_to_bevy(att));
        let (material, _) = bake_equipment(&att.material, 256, stores.images);
        let mat_h = stores.standard.add(material);
        let ent = commands
            .spawn((
                Name::new(att.name.clone()),
                Mesh3d(mesh_h),
                MeshMaterial3d(mat_h),
                Transform {
                    translation: att.bone_local_translation,
                    rotation: att.bone_local_rotation,
                    scale: Vec3::ONE,
                },
            ))
            .id();
        let parent_ent = joint_entities
            .get(att.parent_bone as usize)
            .copied()
            .unwrap_or(root);
        commands.entity(parent_ent).add_child(ent);
    }

    if !equipped.simulated_cloth.is_empty() {
        let bone_parents: Vec<Option<u16>> = bones.iter().map(|b| b.parent).collect();
        let inv_binds: Vec<Mat4> = bones.iter().map(|b| b.inverse_bind_matrix).collect();
        let cloth_colliders = if equipped.cloth_colliders.is_empty() {
            equipped
                .character
                .colliders
                .iter()
                .map(|c| ClothBoneCollider {
                    bone: c.bone,
                    bind_start: c.start,
                    bind_end: c.end,
                    radius: c.radius + 0.022,
                })
                .collect()
        } else {
            equipped.cloth_colliders.clone()
        };
        commands.entity(root).insert(CharacterClothRig {
            bone_entities: joint_entities.clone(),
            bone_parents,
            inverse_bind_matrices: inv_binds,
            cloth_colliders,
        });
    }

    commands.entity(root).insert(AshlarPerson {
        bone_entities: bone_map,
        socket_entities,
        body_entity: body_ent,
        eyelash_entity,
        morph_names,
        shaped_parts,
    });

    SpawnedCharacter {
        root,
        joints: joint_entities,
        morph_entity: Some(body_ent),
    }
}

#[allow(clippy::too_many_lines, clippy::similar_names)]
fn step_simulated_cloth(
    time: Res<Time>,
    wind: Res<ClothWind>,
    rigs: Query<&CharacterClothRig>,
    transforms: Query<&Transform>,
    mut cloths: Query<&mut SimulatedCloth>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let dt = time.delta_secs();
    if dt <= 1e-6 {
        return;
    }

    let mut rig_cache: BTreeMap<Entity, (Vec<Mat4>, Vec<WorldCapsule>)> = BTreeMap::new();
    for mut cloth in &mut cloths {
        let root = cloth.character_root;
        let entry = rig_cache.entry(root).or_insert_with(|| {
            let Ok(rig) = rigs.get(root) else {
                return (Vec::new(), Vec::new());
            };
            let n = rig.bone_entities.len();
            let mut model_mats = vec![Mat4::IDENTITY; n];
            let mut skin_mats = vec![Mat4::IDENTITY; n];
            for i in 0..n {
                let local_m = transforms
                    .get(rig.bone_entities[i])
                    .map_or(Mat4::IDENTITY, Transform::to_matrix);
                let parent_m = rig.bone_parents[i]
                    .and_then(|p| model_mats.get(p as usize).copied())
                    .unwrap_or(Mat4::IDENTITY);
                model_mats[i] = parent_m * local_m;
                skin_mats[i] = model_mats[i] * rig.inverse_bind_matrices[i];
            }
            let capsules = posed_cloth_capsules(&rig.cloth_colliders, &skin_mats);
            (skin_mats, capsules)
        });

        let (skin_mats, capsules) = (&entry.0, &entry.1);
        if skin_mats.is_empty() {
            continue;
        }

        let cloth_ref = cloth.as_mut();
        let mut targets = std::mem::take(&mut cloth_ref.state.targets);
        cloth_ref
            .data
            .compute_skinned_targets(skin_mats, &mut targets);
        cloth_ref
            .state
            .step(&cloth_ref.data, &targets, capsules, wind.velocity, dt);
        cloth_ref.state.targets = targets;

        if let Some(mut mesh) = meshes.get_mut(&cloth_ref.mesh_handle) {
            if let Some(VertexAttributeValues::Float32x3(pos_attr)) =
                mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                && pos_attr.len() == cloth_ref.state.positions.len()
            {
                for (dst, src) in pos_attr.iter_mut().zip(&cloth_ref.state.positions) {
                    *dst = src.to_array();
                }
            }
            if let Some(VertexAttributeValues::Float32x3(norm_attr)) =
                mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
                && norm_attr.len() == cloth_ref.state.normals.len()
            {
                for (dst, src) in norm_attr.iter_mut().zip(&cloth_ref.state.normals) {
                    *dst = src.to_array();
                }
            }
        }
    }
}
