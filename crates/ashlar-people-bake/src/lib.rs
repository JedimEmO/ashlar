//! Bevy 0.20 adapter plugin for ashlar's people.
//!
//! Uploads [`EquippedCharacter`] directly into Bevy 0.20 [`Mesh`],
//! [`SkinnedMesh`], [`MeshMorphWeights`], real-time XPBD [`SimulatedCloth`],
//! procedural skin/eye/eyelash/hair/equipment [`Image`]s, a procedural Studio
//! HDR IBL cubemap, and native **Bevy 0.20 WESL** shaders:
//! - [`SkinMaterial`] (`skin_sss.wesl`): per-channel soft diffuse, shadowed back-lighting,
//!   a two-lobe specular and close-up pores.
//! - [`HairMaterial`] (`hair_kajiya.wesl`): anisotropic strand highlight, darker roots and
//!   cut-out cards.
//! - [`EyeMaterial`] (`eye_wet.wesl`): corneal refraction parallax under a wet clearcoat.
//! - [`ClothMaterial`] (`cloth_sheen.wesl`): grazing fibre sheen for garments and simulated cloth.
//!
//! Every material is lit by Bevy's own PBR lighting, so characters respond to any
//! light, shadow, environment map and exposure the scene uses.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
#[cfg(feature = "bc")]
mod compress;
mod cook;
mod distant;
mod texture;
mod workshop;

use std::collections::BTreeMap;

pub use ashlar_people_bevy::*;
#[cfg(feature = "bc")]
pub use compress::block_compressed;
pub use cook::{COOK_REVISION, CookError, capture, near_only};
pub use distant::{DISTANT_LEVELS, DistantLevel, drawn_far};
pub use texture::{TextureRole, TextureWrap, filtered_sampler, texture_image};
pub use workshop::{PeopleDetail, PeopleWorkshop, stores_of};

use ashlar_people::{BakedMesh, MaterialBinding};
use ashlar_people_skin::{HairTextureSet, MaterialSynthCatalog, RgbaImage, SkinTextureSet};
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
        Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    },
};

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

/// Shared resource holding the procedural Studio Softbox HDR cubemap (`Rgba16Float`)
/// ready to attach to any camera via Bevy 0.20's `GeneratedEnvironmentMapLight`.
#[derive(Resource, Clone, Debug)]
pub struct StudioEnvironmentMap {
    /// Handle to the 6-face HDR cubemap image.
    pub cubemap: Handle<Image>,
}

/// The workshop's side of the people: the runtime plugin, the cloth simulation that
/// follows its poses, and the studio's environment map.
#[derive(Default)]
pub struct AshlarPeopleWorkshopPlugin;

impl Plugin for AshlarPeopleWorkshopPlugin {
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
/// Share of the light outside that reaches the front of the teeth.
const MOUTH_INTERIOR_LIGHT: f32 = 0.5;

/// How far into the mouth the light falls to a little over a third, in metres.
const MOUTH_DEPTH_M: f32 = 0.012;

/// The colour of the light deep in the mouth, which has come in off its walls, for the
/// light outside.
const MOUTH_WALLS: [f32; 3] = [1.0, 0.6, 0.55];

/// Each vertex's share of the light, as a vertex colour: most of it at `front`, the
/// front of the teeth, falling off into the mouth and warming as it does, and less again
/// on a face turned away from the opening. Even at the front a good part of the light
/// has come in off the lips and the tongue.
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

/// Direction from the subject to the fill panel in [`generate_studio_hdr_cubemap`].
pub const STUDIO_FILL_DIRECTION: Vec3 = Vec3::new(-0.77, 0.11, 0.63);
/// Direction from the subject to the rim strip in [`generate_studio_hdr_cubemap`].
pub const STUDIO_RIM_DIRECTION: Vec3 = Vec3::new(-0.30, 0.58, -0.84);

/// Radiance of a rectangular panel seen along `dir`, with a soft edge.
///
/// `half_size` is the tangent of the half-angles the panel covers across and up.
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

/// Synthesize a `face_size × face_size × 6` `Rgba16Float` studio environment for
/// Bevy 0.20's `GeneratedEnvironmentMapLight`.
///
/// It holds a dim neutral room and three panels: a key softbox, a wide fill and a rim
/// strip, at [`STUDIO_KEY_DIRECTION`], [`STUDIO_FILL_DIRECTION`] and
/// [`STUDIO_RIM_DIRECTION`]. The panels are small enough to read as shaped highlights
/// in an eye or on polished plate, which a broad glow does not.
#[allow(clippy::many_single_char_names)]
pub fn generate_studio_hdr_cubemap(face_size: u32) -> Image {
    let n = face_size as usize;
    let mut bytes = Vec::with_capacity(n * n * 6 * 8);

    for face in 0..6u32 {
        for py in 0..n {
            let v = ((py as f32 + 0.5) / (n as f32)) * 2.0 - 1.0;
            for px in 0..n {
                let u = ((px as f32 + 0.5) / (n as f32)) * 2.0 - 1.0;
                let dir = match face {
                    0 => Vec3::new(1.0, -v, -u),  // +X
                    1 => Vec3::new(-1.0, -v, u),  // -X
                    2 => Vec3::new(u, 1.0, v),    // +Y
                    3 => Vec3::new(u, -1.0, -v),  // -Y
                    4 => Vec3::new(u, -v, 1.0),   // +Z
                    _ => Vec3::new(-u, -v, -1.0), // -Z
                }
                .normalize();

                // A dim room: a dark floor rising to a slightly brighter ceiling.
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

/// Compact pure-Rust IEEE-754 `f32 -> f16` encoder for HDR cubemap texels.
fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    let frac = bits & 0x007F_FFFF;
    if exp <= 0 {
        sign
    } else if exp >= 31 {
        sign | 0x7BFF // clamp to max finite f16 (65504.0)
    } else {
        sign | ((exp as u16) << 10) | ((frac >> 13) as u16)
    }
}

/// Handle bundle returned by spawn helpers.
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

/// Live real-time XPBD cloth simulation component attached to flowing garments
/// (cloaks, capes, tunic skirts, and waist tabards).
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

/// Optional procedural skin, eye, eyelash, hair, and woven garment assets
/// uploaded alongside an [`EquippedCharacter`].
#[derive(Default)]
pub struct CharacterRenderAssets<'a> {
    /// Procedural biophysical skin textures (albedo, micro-pore normal, ORM).
    pub skin_textures: Option<&'a SkinTextureSet>,
    /// Dissolve hair-card edges with hashed alpha instead of a hard cutoff.
    ///
    /// The result is noise that temporal anti-aliasing resolves into soft strands, so set
    /// this only for a camera with `TemporalAntiAliasing`.
    pub soft_hair_edges: bool,
    /// Side of each garment's maps in pixels. Zero means 1024. A garment's weave tiles,
    /// so a smaller map loses thread detail up close and nothing else.
    pub garment_map_size: u32,
    /// Simulate skirts and cloaks on the CPU each frame. Without it they are skinned to
    /// the body like any other garment, which costs nothing per frame.
    pub simulate_cloth: bool,
    /// Use only [`StandardMaterial`] and leave the skin, hair, eye and cloth stores untouched.
    pub standard_materials_only: bool,
    /// Procedural eye iris/sclera texture.
    pub eye_texture: Option<&'a RgbaImage>,
    /// Procedural eye mesh (`build_eye_meshes`).
    pub eye_mesh: Option<&'a BakedMesh>,
    /// Procedural feathered eyelash RGBA texture (`generate_eyelash_texture`).
    pub eyelash_texture: Option<&'a RgbaImage>,
    /// Procedural 3D curved eyelash mesh with blink morphs (`build_eyelash_meshes`).
    pub eyelash_mesh: Option<&'a BakedMesh>,
    /// Procedural glossy wet lower-lid tear meniscus & lacrimal caruncle mesh (`build_tear_meniscus_meshes`).
    pub tear_meniscus_mesh: Option<&'a BakedMesh>,
    /// Procedural directional individual-hair eyebrow RGBA texture (`generate_eyebrow_texture`).
    pub eyebrow_texture: Option<&'a RgbaImage>,
    /// Procedural 2-layer 3D curved eyebrow hair-card mesh (`build_eyebrow_meshes`).
    pub eyebrow_mesh: Option<&'a BakedMesh>,
    /// Procedural combed base hair volume texture set (albedo + strand normal map).
    pub hair_textures: Option<&'a HairTextureSet>,
    /// Procedural sculpted base hair volume geometry (`build_procedural_hair_mesh`).
    pub hair_mesh: Option<&'a BakedMesh>,
    /// Procedural feathered hair-card ribbon atlas (`generate_hair_card_atlas`).
    pub hair_card_textures: Option<&'a HairTextureSet>,
    /// Procedural layered hair-card ribbons (`build_hair_cards_mesh`).
    pub hair_cards_mesh: Option<&'a BakedMesh>,
    /// Procedural feathered beard texture set (`generate_beard_texture`).
    pub beard_textures: Option<&'a HairTextureSet>,
    /// Procedural 3D contoured beard & mustache under-volume mesh (`build_beard_mesh`).
    pub beard_mesh: Option<&'a BakedMesh>,
    /// Dedicated individual-whisker beard-card atlas (`generate_beard_card_atlas`).
    pub beard_card_textures: Option<&'a HairTextureSet>,
    /// Procedural layered directional 3D beard hair-card tufts (`build_beard_cards_mesh`).
    pub beard_cards_mesh: Option<&'a BakedMesh>,
    /// Optional custom Ashlar-style procedural material catalog for equipment
    /// (defaults to [`MaterialSynthCatalog::with_builtins`]).
    pub material_catalog: Option<&'a MaterialSynthCatalog>,
}

/// Convert a pure-Rust [`RgbaImage`] into a Bevy 0.20 [`Image`] with a single level.
///
/// Use [`texture_image`] for anything drawn on a character; this is for lookup tables.
pub fn rgba_to_bevy_image(src: &RgbaImage) -> Image {
    let format = if src.is_srgb {
        TextureFormat::Rgba8UnormSrgb
    } else {
        TextureFormat::Rgba8Unorm
    };
    let mut img = Image::new(
        Extent3d {
            width: src.width,
            height: src.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        src.data.clone(),
        format,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    img
}

/// Convert a [`BakedMesh`] (body, garment, eyelash, hair, or armour) into a Bevy 0.20
/// [`Mesh`] with skinning attributes and optional GPU morph targets.
///
/// Entities rendering this mesh **must** carry a [`SkinnedMesh`] component so Bevy binds
/// `skinned_mesh_layout`; for CPU-deformed meshes such as [`SimulatedCloth`], use
/// [`baked_mesh_to_bevy_unskinned`] instead.
pub fn baked_mesh_to_bevy(mesh: &BakedMesh) -> Mesh {
    baked_mesh_to_bevy_inner(mesh, true)
}

/// Convert a [`BakedMesh`] into an unskinned Bevy 0.20 [`Mesh`] (omitting joint indices,
/// joint weights, and morph targets) suitable for CPU-simulated cloth entities that do not
/// carry a [`SkinnedMesh`] component.
pub fn baked_mesh_to_bevy_unskinned(mesh: &BakedMesh) -> Mesh {
    baked_mesh_to_bevy_inner(mesh, false)
}

fn baked_mesh_to_bevy_inner(mesh: &BakedMesh, skinned: bool) -> Mesh {
    let mut bmesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );

    let positions: Vec<[f32; 3]> = mesh.positions.iter().map(Vec3::to_array).collect();
    let normals: Vec<[f32; 3]> = mesh.normals.iter().map(Vec3::to_array).collect();
    let tangents: Vec<[f32; 4]> = mesh.tangents.iter().map(Vec4::to_array).collect();
    let uvs: Vec<[f32; 2]> = mesh.uvs.iter().map(Vec2::to_array).collect();

    bmesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    bmesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    bmesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    bmesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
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

/// Convert a rigid [`FittedAttachment`] into a static Bevy 0.20 [`Mesh`].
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

/// Convert a [`MaterialBinding`] into a Bevy 0.20 [`StandardMaterial`].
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

/// Spawn a complete [`EquippedCharacter`] using plain `StandardMaterial` fallbacks.
pub fn spawn_equipped_character(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    inverse_bindposes: &mut Assets<SkinnedMeshInverseBindposes>,
    equipped: &EquippedCharacter,
    root_transform: Transform,
) -> SpawnedCharacter {
    let mut dummy_images = Assets::<Image>::default();
    let mut dummy_skin = Assets::<SkinMaterial>::default();
    let mut dummy_hair = Assets::<HairMaterial>::default();
    let mut dummy_eye = Assets::<EyeMaterial>::default();
    let mut dummy_cloth = Assets::<ClothMaterial>::default();
    let mut stores = CharacterMaterialStores {
        meshes,
        images: &mut dummy_images,
        standard: materials,
        skin: &mut dummy_skin,
        hair: &mut dummy_hair,
        eye: &mut dummy_eye,
        cloth: &mut dummy_cloth,
        inverse_bindposes,
    };
    spawn_equipped_character_styled(
        commands,
        &mut stores,
        equipped,
        &CharacterRenderAssets {
            standard_materials_only: true,
            simulate_cloth: true,
            ..default()
        },
        root_transform,
    )
}

/// Spawn a complete [`EquippedCharacter`] with native Bevy 0.20 WESL skin SSS,
/// corneal-parallax wet eyes, 3D blink-coupled eyelashes, Kajiya-Kay dual-lobe
/// layered hair cards, and woven fabric garments.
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

    // Spawn joint entities in topological order.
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

    // Spawn canonical socket anchor entities parented to their target bones.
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

    // Spawn skinned body mesh + morph weights + WESL SkinMaterial.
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
        let clamp = TextureWrap::CLAMP;
        let albedo_h = stores
            .images
            .add(texture_image(&st.albedo, TextureRole::Color, clamp));
        let normal_h = stores
            .images
            .add(texture_image(&st.normal, TextureRole::Normal, clamp));
        let orm_h = stores
            .images
            .add(texture_image(&st.orm, TextureRole::Data, clamp));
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
        // Skin reflects 2.8% at normal incidence. The broad lobe is the skin itself and
        // the clearcoat is the thin, sharper film of oil on top of it.
        base_skin_std.reflectance = 0.36;
        base_skin_std.clearcoat = 0.11;
        base_skin_std.clearcoat_perceptual_roughness = 0.38;
        // Light entering thin parts such as ears and nostrils comes out the far side.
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
            extension: SkinExtension {
                indoor: Vec4::ZERO,
                params: Vec4::new(equipped.character.spec.appearance.melanin, 0.8, 0.6, 1.0),
            },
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

    // Spawn auxiliary anatomical meshes (teeth, tongue).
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
        // Teeth and tongue sit inside the mouth, which no light or sky reaches. Lit as
        // if in the open they show through the lips as a bright, sky-tinted line.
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
        // The lower teeth and the tongue drop with the jaw.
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

    // Spawn procedural corneal-parallax wet eyes (EyeMaterial).
    if let Some(eye_mesh) = render_assets.eye_mesh {
        let eye_mesh_h = stores.meshes.add(baked_mesh_to_bevy(eye_mesh));
        let eye_base = if let Some(et) = render_assets.eye_texture {
            let tex_h =
                stores
                    .images
                    .add(texture_image(et, TextureRole::Color, TextureWrap::CLAMP));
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
            extension: EyeExtension {
                indoor: Vec4::ZERO,
                params: Vec4::new(0.009, ashlar_people_skin::IRIS_RADIUS_UV, 0.0, 0.0),
            },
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

    // Spawn 3D blink-coupled curved eyelashes.
    let mut eyelash_entity = None;
    if let Some(lash_mesh) = render_assets.eyelash_mesh {
        let lash_mesh_h = stores.meshes.add(baked_mesh_to_bevy(lash_mesh));
        let lash_mat = if let Some(lt) = render_assets.eyelash_texture {
            let tex_h =
                stores
                    .images
                    .add(texture_image(lt, TextureRole::Cutout, TextureWrap::CLAMP));
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(tex_h),
                alpha_mode: AlphaMode::Mask(texture::CUTOUT_ALPHA),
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
            // A flat card would shadow the lid as a solid quad.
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

    // Spawn wet lower-lid tear meniscus & pink lacrimal caruncles.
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
                // A flat card would shadow the lid as a solid quad.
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

    // Spawn 2-layer 3D curved eyebrow hair cards (AlphaMode::Blend for silky feathered hairs).
    if let Some(brow_mesh) = render_assets.eyebrow_mesh {
        let brow_mesh_h = stores.meshes.add(baked_mesh_to_bevy(brow_mesh));
        let brow_mat = if let Some(bt) = render_assets.eyebrow_texture {
            let tex_h =
                stores
                    .images
                    .add(texture_image(bt, TextureRole::Color, TextureWrap::CLAMP));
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
        let ent = commands
            .spawn((
                Name::new("human_eyebrows"),
                // A flat card would shadow the lid as a solid quad.
                NotShadowCaster,
                Mesh3d(brow_mesh_h),
                MeshMaterial3d(brow_mat_h),
                SkinnedMesh {
                    inverse_bindposes: ibp_handle.clone(),
                    joints: joint_entities.clone(),
                },
                Transform::IDENTITY,
            ))
            .id();
        commands.entity(root).add_child(ent);
    }

    // Linear hair pigment for Kajiya-Kay secondary specular & backlit rim scatter.
    let raw_hair = Vec3::from_array(equipped.character.spec.appearance.hair_color)
        .clamp(Vec3::splat(0.02), Vec3::splat(0.95));
    let hair_lin = Vec3::new(
        raw_hair.x.powf(2.15),
        raw_hair.y.powf(2.15),
        raw_hair.z.powf(2.15),
    );

    // The highlight picks up some pigment on its way through the strand.
    let tinted = (hair_lin * 3.0 + Vec3::splat(0.25)).min(Vec3::ONE);
    let hair_specular = Color::linear_rgb(tinted.x, tinted.y, tinted.z);
    let soft_edges = f32::from(u8::from(render_assets.soft_hair_edges));
    // Hashed edges want the true fractional coverage in each mip, a cutoff wants it preserved.
    let card_role = if render_assets.soft_hair_edges {
        TextureRole::Color
    } else {
        TextureRole::Cutout
    };

    // Spawn base sculpted combed hair volume shell (HairMaterial).
    if let Some(hair_mesh) = render_assets.hair_mesh {
        let hair_mesh_h = stores.meshes.add(baked_mesh_to_bevy(hair_mesh));
        let mut hair_std = if let Some(ht) = render_assets.hair_textures {
            let alb_img = texture_image(&ht.albedo, TextureRole::Color, TextureWrap::REPEAT_U);
            let norm_img = texture_image(&ht.normal, TextureRole::Normal, TextureWrap::REPEAT_U);
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(stores.images.add(alb_img)),
                normal_map_texture: Some(stores.images.add(norm_img)),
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
            extension: HairExtension {
                indoor: Vec4::ZERO,
                params: Vec4::new(0.8, 0.5, 0.5, 0.4),
                tint: hair_lin.extend(soft_edges),
            },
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

    // Spawn layered feathered hair-card ribbons (HairMaterial + AlphaMode::Mask + double_sided).
    if let Some(cards_mesh) = render_assets.hair_cards_mesh {
        let cards_mesh_h = stores.meshes.add(baked_mesh_to_bevy(cards_mesh));
        let mut cards_std = if let Some(ht) = render_assets.hair_card_textures {
            let alb_h = stores
                .images
                .add(texture_image(&ht.albedo, card_role, TextureWrap::CLAMP));
            let norm_h = stores.images.add(texture_image(
                &ht.normal,
                TextureRole::Normal,
                TextureWrap::CLAMP,
            ));
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(alb_h),
                normal_map_texture: Some(norm_h),
                alpha_mode: AlphaMode::Mask(texture::CUTOUT_ALPHA),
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
            extension: HairExtension {
                indoor: Vec4::ZERO,
                params: Vec4::new(0.85, 0.7, 0.45, 0.8),
                tint: hair_lin.extend(soft_edges),
            },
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

    // Spawn contoured 3D short beard & mustache with feathered bristle alpha edge!
    if let Some(beard_mesh) = render_assets.beard_mesh {
        let beard_mesh_h = stores.meshes.add(baked_mesh_to_bevy(beard_mesh));
        let mut beard_std = if let Some(bt) =
            render_assets.beard_textures.or(render_assets.hair_textures)
        {
            let alb_img = texture_image(&bt.albedo, TextureRole::Color, TextureWrap::REPEAT_U);
            let norm_img = texture_image(&bt.normal, TextureRole::Normal, TextureWrap::REPEAT_U);
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(stores.images.add(alb_img)),
                normal_map_texture: Some(stores.images.add(norm_img)),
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
            extension: HairExtension {
                indoor: Vec4::ZERO,
                params: Vec4::new(0.5, 0.4, 0.3, 0.2),
                tint: hair_lin.extend(soft_edges),
            },
        });
        let b_ent = commands
            .spawn((
                Name::new("human_beard"),
                Mesh3d(beard_mesh_h),
                MeshMaterial3d(beard_mat_h),
                SkinnedMesh {
                    inverse_bindposes: ibp_handle.clone(),
                    joints: joint_entities.clone(),
                },
                Transform::IDENTITY,
            ))
            .id();
        commands.entity(root).add_child(b_ent);
    }

    // Spawn layered directional 3D beard hair-card tufts (HairMaterial + AlphaToCoverage).
    if let Some(bc_mesh) = render_assets.beard_cards_mesh {
        let bc_mesh_h = stores.meshes.add(baked_mesh_to_bevy(bc_mesh));
        let mut bc_std = if let Some(ht) = render_assets
            .beard_card_textures
            .or(render_assets.hair_card_textures)
        {
            let alb_h = stores
                .images
                .add(texture_image(&ht.albedo, card_role, TextureWrap::CLAMP));
            let norm_h = stores.images.add(texture_image(
                &ht.normal,
                TextureRole::Normal,
                TextureWrap::CLAMP,
            ));
            StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(alb_h),
                normal_map_texture: Some(norm_h),
                alpha_mode: AlphaMode::Mask(texture::CUTOUT_ALPHA),
                double_sided: true,
                cull_mode: None,
                metallic: 0.0,
                perceptual_roughness: 0.74,
                ..default()
            }
        } else {
            material_binding_to_standard(&bc_mesh.material)
        };
        // Whiskers are sparse: thinned to a little over half, the tufts let the soft
        // shell underneath show through and stop reading as solid dabs of paint.
        if render_assets.soft_hair_edges {
            bc_std.base_color = Color::WHITE.with_alpha(0.6);
        }
        bc_std.reflectance = 0.3;
        bc_std.specular_tint = hair_specular;
        bc_std.anisotropy_strength = 0.6;
        let bc_mat_h = stores.hair.add(ExtendedMaterial {
            base: bc_std,
            extension: HairExtension {
                indoor: Vec4::ZERO,
                params: Vec4::new(0.6, 0.6, 0.3, 0.4),
                tint: hair_lin.extend(soft_edges),
            },
        });
        let bc_ent = commands
            .spawn((
                Name::new("human_beard_cards"),
                // Tufts this dense shadow one another to black.
                NotShadowCaster,
                Mesh3d(bc_mesh_h),
                MeshMaterial3d(bc_mat_h),
                SkinnedMesh {
                    inverse_bindposes: ibp_handle.clone(),
                    joints: joint_entities.clone(),
                },
                Transform::IDENTITY,
            ))
            .id();
        commands.entity(root).add_child(bc_ent);
    }

    // Spawn all skinned & live-simulated equipment using the Ashlar MaterialSynthCatalog!
    let default_catalog = MaterialSynthCatalog::with_builtins();
    let catalog = render_assets.material_catalog.unwrap_or(&default_catalog);
    let rest_caps = if equipped.cloth_colliders.is_empty() {
        rest_pose_capsules(&equipped.character.colliders)
    } else {
        rest_cloth_capsules(&equipped.cloth_colliders)
    };

    // Material handles are shared within a character build, including mirrored pieces.
    let mut material_cache: Vec<(MaterialBinding, u32, StandardMaterial, f32)> = Vec::new();
    let mut bake_equipment = |binding: &MaterialBinding, size, images: &mut Assets<Image>| {
        if let Some((_, _, material, sheen)) = material_cache
            .iter()
            .find(|(key, resolution, _, _)| key == binding && *resolution == size)
        {
            return (material.clone(), *sheen);
        }
        let set = catalog.synthesize(binding, size);
        let wrap = TextureWrap {
            repeat_u: true,
            repeat_v: binding.repeats_v(),
        };
        let mut upload =
            |src: &RgbaImage, role: TextureRole| images.add(texture_image(src, role, wrap));
        let orm = upload(&set.orm, TextureRole::Data);
        let material = StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: Some(upload(&set.albedo, TextureRole::Color)),
            normal_map_texture: Some(upload(&set.normal, TextureRole::Normal)),
            metallic_roughness_texture: Some(orm.clone()),
            occlusion_texture: Some(orm),
            metallic: 1.0,
            perceptual_roughness: 1.0,
            double_sided: binding.is_double_sided(),
            cull_mode: (!binding.is_double_sided())
                .then_some(bevy::render::render_resource::Face::Back),
            uv_transform: bevy::math::Affine2::from_scale(Vec2::from_array(set.uv_scale)),
            ..material_binding_to_standard(binding)
        };
        material_cache.push((binding.clone(), size, material.clone(), set.sheen));
        (material, set.sheen)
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
            // Pre-settle 20 frames so frame 0 opens naturally draped, then simulate live every frame!
            // SimulatedCloth deforms vertices on CPU without a SkinnedMesh component, so we MUST
            // omit ATTRIBUTE_JOINT_INDEX / ATTRIBUTE_JOINT_WEIGHT to match Bevy's mesh_layout.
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

        // Synthesize Ashlar-keyed 512px PBR maps (albedo + normal + ORM + cloth sheen).
        let garment_size = match render_assets.garment_map_size {
            0 => 1024,
            size => size,
        };
        let (std_mat, sheen) = bake_equipment(&eq.material, garment_size, stores.images);
        let ent = if sheen > 0.05 && !render_assets.standard_materials_only {
            let cloth_mat_h = stores.cloth.add(ExtendedMaterial {
                base: std_mat,
                extension: ClothExtension {
                    indoor: Vec4::ZERO,
                    params: Vec4::new(sheen, 0.0, 0.0, 0.0),
                },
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

    // Spawn rigid socket attachments parented directly under their target bone.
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

    // Attach live cloth simulation skeleton & bone-attached body capsule rig if any cloth is present!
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

/// Real-time XPBD cloth simulation system updating every [`SimulatedCloth`]
/// entity against its character's live animated skeleton and body capsules.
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

    // Cache evaluated skin matrices & animated body capsules per character root.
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

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar_people::{
        CharacterSpec, MaterialBinding, PbrFallback, RuntimeMorphTarget, build_synthetic_pack,
    };
    use ashlar_people_wardrobe::{EquipmentLoadout, EquipmentRegistry, WardrobeSpec, starter};
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn the_inside_of_the_mouth_darkens_and_warms_away_from_the_front_of_the_teeth() {
        let mut part = sample_baked_mesh();
        // A face of the incisors at the front, a molar 3 cm back, and a face at the front
        // turned into the mouth.
        part.positions = vec![
            Vec3::new(0.0, 1.6, 0.15),
            Vec3::new(0.03, 1.6, 0.12),
            Vec3::new(0.0, 1.6, 0.15),
        ];
        part.normals = vec![Vec3::Z, Vec3::X, -Vec3::Z];
        let shade = mouth_shade(&part, 0.15);
        let light = |c: [f32; 4]| c[0] + c[1] + c[2];
        assert!(light(shade[0]) > 4.0 * light(shade[1]), "{shade:?}");
        assert!(
            light(shade[0]) > light(shade[2]),
            "a face turned away gets less"
        );
        let warmth = |c: [f32; 4]| c[0] / c[2];
        assert!(
            warmth(shade[1]) > warmth(shade[0]) && warmth(shade[0]) > 1.0,
            "{shade:?}"
        );
        assert!(shade.iter().all(|c| c[0] <= 1.0 && c[2] > 0.0));
    }

    fn sample_baked_mesh() -> BakedMesh {
        BakedMesh {
            name: "test_cloak".into(),
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            normals: vec![Vec3::Z; 3],
            tangents: vec![Vec4::new(1.0, 0.0, 0.0, 1.0); 3],
            uvs: vec![Vec2::ZERO, Vec2::X, Vec2::Y],
            joint_indices: vec![[0, 0, 0, 0]; 3],
            joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            indices: vec![0, 1, 2],
            morph_targets: vec![RuntimeMorphTarget {
                name: "dummy".into(),
                position_deltas: vec![Vec3::ZERO; 3],
                normal_deltas: vec![Vec3::ZERO; 3],
            }],
            material: MaterialBinding::new("cloth:cloak", PbrFallback::default()),
        }
    }

    #[test]
    fn unskinned_mesh_omits_skinning_and_morph_attributes() {
        let baked = sample_baked_mesh();

        let skinned = baked_mesh_to_bevy(&baked);
        assert!(skinned.contains_attribute(Mesh::ATTRIBUTE_JOINT_INDEX));
        assert!(skinned.contains_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT));
        assert!(skinned.has_morph_targets());

        let unskinned = baked_mesh_to_bevy_unskinned(&baked);
        assert!(unskinned.contains_attribute(Mesh::ATTRIBUTE_POSITION));
        assert!(unskinned.contains_attribute(Mesh::ATTRIBUTE_NORMAL));
        assert!(unskinned.contains_attribute(Mesh::ATTRIBUTE_TANGENT));
        assert!(unskinned.contains_attribute(Mesh::ATTRIBUTE_UV_0));
        assert!(!unskinned.contains_attribute(Mesh::ATTRIBUTE_JOINT_INDEX));
        assert!(!unskinned.contains_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT));
        assert!(!unskinned.has_morph_targets());
    }

    #[test]
    fn spawned_equipped_character_matches_bevy_bind_group_layouts() {
        let pack = build_synthetic_pack();
        let spec = CharacterSpec::default();
        let reg = EquipmentRegistry::with_builtins();
        let loadout = EquipmentLoadout {
            attachments: vec![starter::starter_longsword()],
            ..EquipmentLoadout::default()
        };
        let equipped = reg
            .assemble_wardrobe(&pack, &spec, &WardrobeSpec::default(), &loadout)
            .expect("equip ranger");
        assert!(
            !equipped.simulated_cloth.is_empty(),
            "ranger preset must spawn simulated cloth"
        );

        let mut world = World::new();
        world.insert_resource(Assets::<Mesh>::default());
        world.insert_resource(Assets::<Image>::default());
        world.insert_resource(Assets::<StandardMaterial>::default());
        world.insert_resource(Assets::<SkinMaterial>::default());
        world.insert_resource(Assets::<HairMaterial>::default());
        world.insert_resource(Assets::<EyeMaterial>::default());
        world.insert_resource(Assets::<ClothMaterial>::default());
        world.insert_resource(Assets::<SkinnedMeshInverseBindposes>::default());

        world
            .run_system_once(
                move |mut commands: Commands,
                      mut meshes: ResMut<Assets<Mesh>>,
                      mut images: ResMut<Assets<Image>>,
                      mut standard: ResMut<Assets<StandardMaterial>>,
                      mut skin: ResMut<Assets<SkinMaterial>>,
                      mut hair: ResMut<Assets<HairMaterial>>,
                      mut eye: ResMut<Assets<EyeMaterial>>,
                      mut cloth: ResMut<Assets<ClothMaterial>>,
                      mut ibp: ResMut<Assets<SkinnedMeshInverseBindposes>>| {
                    let mut stores = CharacterMaterialStores {
                        meshes: &mut meshes,
                        images: &mut images,
                        standard: &mut standard,
                        skin: &mut skin,
                        hair: &mut hair,
                        eye: &mut eye,
                        cloth: &mut cloth,
                        inverse_bindposes: &mut ibp,
                    };
                    spawn_equipped_character_styled(
                        &mut commands,
                        &mut stores,
                        &equipped,
                        &CharacterRenderAssets {
                            simulate_cloth: true,
                            ..default()
                        },
                        Transform::IDENTITY,
                    );
                },
            )
            .expect("spawn system");

        let mut mesh_count = 0usize;
        let mut sim_cloth_count = 0usize;
        let mut query = world.query::<(
            Option<&Name>,
            &Mesh3d,
            Option<&SkinnedMesh>,
            Option<&MeshMorphWeights>,
            Option<&SimulatedCloth>,
        )>();
        let meshes = world.resource::<Assets<Mesh>>();
        for (name, mesh3d, skinned, morphs, sim_cloth) in query.iter(&world) {
            let mesh = meshes.get(&mesh3d.0).expect("mesh asset present");
            let label = name.map_or("<unnamed>", Name::as_str);
            let has_joints = mesh.contains_attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
                || mesh.contains_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT);
            assert_eq!(
                skinned.is_some(),
                has_joints,
                "mesh '{label}' skinning component ({}) disagrees with vertex joint attributes ({has_joints})",
                skinned.is_some()
            );
            assert_eq!(
                morphs.is_some(),
                mesh.has_morph_targets(),
                "mesh '{label}' morph weights component disagrees with mesh morph targets"
            );
            if sim_cloth.is_some() {
                assert!(
                    !has_joints && skinned.is_none(),
                    "simulated cloth '{label}' must be unskinned"
                );
                sim_cloth_count += 1;
            }
            mesh_count += 1;
        }
        assert!(mesh_count > 3, "expected multiple spawned character meshes");
        assert!(
            sim_cloth_count > 0,
            "expected at least one SimulatedCloth entity"
        );
    }
}
