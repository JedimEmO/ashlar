//! The studio's live preview: a person spawned from what the cook would write for them,
//! the studio's softbox environment, and cloth simulated on the CPU.
//!
//! Enabled only by the opt-in `preview` feature, so a game that links
//! `ashlar-people-bevy` never pulls the generators or the cook.
//!
//! [`spawn_preview_person`] takes a person as [`ashlar_people_bake::PeopleWorkshop::drawn_whole`]
//! draws them, which is the cook's own recipe, and spawns each part with the maps and
//! materials a cooked file would load as. What the studio shows is the person a game draws.

use std::collections::BTreeMap;

use ashlar_people::{
    BakedMesh,
    cooked::{CookedAttach, CookedDrawn, PartRole},
};
use ashlar_people_anim as anim;
use ashlar_people_wardrobe::{
    ClothBoneCollider, ClothSimData, ClothSimState, EquippedCharacter, WorldCapsule,
    posed_cloth_capsules, rest_cloth_capsules, rest_pose_capsules,
};
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    light::NotShadowCaster,
    mesh::{
        Indices, PrimitiveTopology, VertexAttributeValues,
        morph::MeshMorphWeights,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
    render::render_resource::{
        Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    },
};

use crate::{
    AnimatePeople, AshlarPeoplePlugin, AshlarPerson, BoneRestPose, ClothMaterial, EyeMaterial,
    HairMaterial, PersonAnimation, PersonRig, SkinMaterial,
    cooked::{AnyMaterial, MaterialValue, image_of, material_value, mesh_of},
    known_bone_name,
};

/// The wind a simulated cloak or skirt settles in before it is first drawn, in metres a
/// second squared: [`ClothWind`]'s default.
const SETTLING_WIND: Vec3 = Vec3::new(0.85, 0.0, -1.65);

/// Global ambient breeze driving real-time simulated cloaks, skirts, and tabards.
#[derive(Resource, Clone, Copy, Debug)]
pub struct ClothWind {
    /// Mean wind acceleration vector in world metres/s².
    pub velocity: Vec3,
}

impl Default for ClothWind {
    fn default() -> Self {
        Self {
            velocity: SETTLING_WIND,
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
/// and the cloth simulation.
#[derive(Default)]
pub struct AshlarPeoplePreviewPlugin;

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

/// Handle bundle returned by [`spawn_preview_person`].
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

/// Mutable Bevy asset stores bundled for [`spawn_preview_person`].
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

/// A [`BakedMesh`] as an unskinned Bevy [`Mesh`] kept in the main world, for cloth the CPU
/// moves every frame.
#[must_use]
pub fn baked_mesh_to_bevy_unskinned(mesh: &BakedMesh) -> Mesh {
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
    bmesh
}

/// Adds `drawn`'s maps and materials to `stores`, as a cooked file's load adds them.
fn materials_of(drawn: &CookedDrawn, stores: &mut CharacterMaterialStores<'_>) -> Vec<AnyMaterial> {
    let images: Vec<Handle<Image>> = drawn
        .images
        .iter()
        .map(|image| stores.images.add(image_of(image)))
        .collect();
    drawn
        .materials
        .iter()
        .map(|material| match material_value(material, &images) {
            MaterialValue::Standard(m) => AnyMaterial::Standard(stores.standard.add(m)),
            MaterialValue::Skin(m) => AnyMaterial::Skin(stores.skin.add(m)),
            MaterialValue::Hair(m) => AnyMaterial::Hair(stores.hair.add(m)),
            MaterialValue::Eye(m) => AnyMaterial::Eye(stores.eye.add(m)),
            MaterialValue::Cloth(m) => AnyMaterial::Cloth(stores.cloth.add(m)),
        })
        .collect()
}

/// Spawns `equipped`, drawn as `drawn`, for a live preview.
///
/// `drawn` is [`ashlar_people_bake::PeopleWorkshop::drawn_whole`] of `equipped`. Each part
/// is spawned with its mesh, maps and material as a cooked file loads them. A garment
/// piece `equipped` simulates is settled in [`ClothWind`]'s default wind and simulated on
/// the CPU each frame by [`AshlarPeoplePreviewPlugin`], unskinned; every other part is
/// skinned to the joints, or hung from its bone.
#[allow(
    clippy::too_many_lines,
    reason = "the skeleton, the sockets, the parts and the cloth rig, in the order they hang"
)]
pub fn spawn_preview_person(
    commands: &mut Commands,
    stores: &mut CharacterMaterialStores<'_>,
    equipped: &EquippedCharacter,
    drawn: &CookedDrawn,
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

    let rest_caps = if equipped.cloth_colliders.is_empty() {
        rest_pose_capsules(&equipped.character.colliders)
    } else {
        rest_cloth_capsules(&equipped.cloth_colliders)
    };
    let materials = materials_of(drawn, stores);
    let meshes: Vec<Handle<Mesh>> = drawn
        .meshes
        .iter()
        .map(|mesh| stores.meshes.add(mesh_of(mesh)))
        .collect();

    let mut body_entity = root;
    let mut morph_names = Vec::new();
    let mut eyelash_entity = None;
    let mut shaped_parts = Vec::new();
    for part in &drawn.parts {
        let simulated = equipped
            .simulated_cloth
            .iter()
            .find(|cloth| cloth.mesh_name == part.name)
            .zip(
                equipped
                    .skinned_equipment
                    .iter()
                    .find(|piece| piece.name == part.name),
            );
        let mut entity = commands.spawn((Name::new(part.name.clone()), Transform::IDENTITY));
        match &materials[part.material as usize] {
            AnyMaterial::Standard(handle) => entity.insert(MeshMaterial3d(handle.clone())),
            AnyMaterial::Skin(handle) => entity.insert(MeshMaterial3d(handle.clone())),
            AnyMaterial::Hair(handle) => entity.insert(MeshMaterial3d(handle.clone())),
            AnyMaterial::Eye(handle) => entity.insert(MeshMaterial3d(handle.clone())),
            AnyMaterial::Cloth(handle) => entity.insert(MeshMaterial3d(handle.clone())),
        };
        if !part.casts_shadows {
            entity.insert(NotShadowCaster);
        }
        let mut parent = root;
        if let Some((cloth, piece)) = simulated {
            let mut state = ClothSimState::new(cloth);
            state.settle_offline(cloth, &rest_caps, SETTLING_WIND, 20);
            let mut settled = piece.clone();
            settled.positions.copy_from_slice(&state.positions);
            settled.normals.copy_from_slice(&state.normals);
            let mesh_handle = stores.meshes.add(baked_mesh_to_bevy_unskinned(&settled));
            entity.insert((
                Mesh3d(mesh_handle.clone()),
                SimulatedCloth {
                    character_root: root,
                    mesh_handle,
                    data: cloth.clone(),
                    state,
                },
                NoFrustumCulling,
            ));
        } else {
            entity.insert(Mesh3d(meshes[part.mesh as usize].clone()));
            if part.morph_weights > 0 {
                entity.insert(MeshMorphWeights::Value {
                    weights: vec![0.0; usize::from(part.morph_weights)],
                });
            }
            match part.attach {
                CookedAttach::Skin => {
                    entity.insert(SkinnedMesh {
                        inverse_bindposes: ibp_handle.clone(),
                        joints: joint_entities.clone(),
                    });
                }
                CookedAttach::Bone {
                    bone,
                    translation,
                    rotation,
                    scale,
                } => {
                    entity.insert(Transform {
                        translation: Vec3::from_array(translation),
                        rotation: Quat::from_array(rotation),
                        scale: Vec3::from_array(scale),
                    });
                    parent = joint_entities
                        .get(usize::from(bone))
                        .copied()
                        .unwrap_or(root);
                }
            }
        }
        let ent = entity.id();
        commands.entity(parent).add_child(ent);
        let shapes: Vec<String> = drawn.meshes[part.mesh as usize]
            .morphs
            .iter()
            .map(|morph| morph.name.clone())
            .collect();
        match part.role {
            PartRole::Body => {
                body_entity = ent;
                morph_names = shapes;
            }
            PartRole::Lashes => eyelash_entity = Some(ent),
            PartRole::Other if simulated.is_none() && !shapes.is_empty() => {
                shaped_parts.push((ent, shapes));
            }
            PartRole::Other => {}
        }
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
        body_entity,
        eyelash_entity,
        morph_names,
        shaped_parts,
    });

    SpawnedCharacter {
        root,
        joints: joint_entities,
        morph_entity: Some(body_entity),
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

#[cfg(test)]
mod tests {
    use ashlar_people::{
        CharacterSpec, MaterialBinding, PbrFallback, RuntimeMorphTarget, build_synthetic_pack,
        cooked::{CookedImage, CookedMesh},
    };
    use ashlar_people_bake::{HairStyle, PeopleDetail, PeopleWorkshop};
    use ashlar_people_wardrobe::{EquipmentLoadout, WardrobeSpec, starter};
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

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
        let cooked = CookedMesh {
            positions: baked.positions.iter().map(Vec3::to_array).collect(),
            normals: baked.normals.iter().map(Vec3::to_array).collect(),
            tangents: baked.tangents.iter().map(Vec4::to_array).collect(),
            uvs: baked.uvs.iter().map(Vec2::to_array).collect(),
            colors: Vec::new(),
            joint_indices: baked.joint_indices.clone(),
            joint_weights: baked.joint_weights.clone(),
            indices: baked.indices.clone(),
            morphs: vec![ashlar_people::cooked::CookedMorph {
                name: "dummy".into(),
                positions: vec![[0.0; 3]; 3],
                normals: vec![[0.0; 3]; 3],
            }],
        };
        let skinned = mesh_of(&cooked);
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

    /// A ranger with a longsword, as the studio would show them, spawned into a world of
    /// its own, with the drawn set they were spawned from.
    fn spawned_ranger() -> (World, CookedDrawn) {
        let detail = PeopleDetail {
            skin: 64,
            eye: 32,
            hair: 32,
            cards: 32,
            garments: 32,
            ..PeopleDetail::PORTRAIT
        };
        let workshop = PeopleWorkshop::new(build_synthetic_pack(), detail);
        let loadout = EquipmentLoadout {
            attachments: vec![starter::starter_longsword()],
            ..EquipmentLoadout::default()
        };
        let equipped = workshop
            .dress_with(
                &CharacterSpec::default(),
                &WardrobeSpec::default(),
                &loadout,
            )
            .expect("equip ranger");
        assert!(
            !equipped.simulated_cloth.is_empty(),
            "ranger preset must spawn simulated cloth"
        );
        let drawn = workshop
            .drawn_whole(&equipped, HairStyle::default())
            .expect("drawn");

        let mut world = World::new();
        world.insert_resource(Assets::<Mesh>::default());
        world.insert_resource(Assets::<Image>::default());
        world.insert_resource(Assets::<StandardMaterial>::default());
        world.insert_resource(Assets::<SkinMaterial>::default());
        world.insert_resource(Assets::<HairMaterial>::default());
        world.insert_resource(Assets::<EyeMaterial>::default());
        world.insert_resource(Assets::<ClothMaterial>::default());
        world.insert_resource(Assets::<SkinnedMeshInverseBindposes>::default());
        let spawn_drawn = drawn.clone();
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
                    spawn_preview_person(
                        &mut commands,
                        &mut stores,
                        &equipped,
                        &spawn_drawn,
                        Transform::IDENTITY,
                    );
                },
            )
            .expect("spawn system");
        (world, drawn)
    }

    #[test]
    fn spawned_equipped_character_matches_bevy_bind_group_layouts() {
        let (mut world, _) = spawned_ranger();
        let mut mesh_count = 0usize;
        let mut sim_cloth_count = 0usize;
        let mut rigid = 0usize;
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
            if !has_joints && sim_cloth.is_none() {
                rigid += 1;
            }
            mesh_count += 1;
        }
        assert!(mesh_count > 3, "expected multiple spawned character meshes");
        assert!(
            sim_cloth_count > 0,
            "expected at least one SimulatedCloth entity"
        );
        assert!(rigid > 0, "the longsword hangs from its bone");
    }

    #[test]
    fn the_previews_data_maps_are_the_cooks_bytes_and_not_srgb() {
        let (world, drawn) = spawned_ranger();
        let images = world.resource::<Assets<Image>>();
        let standard = world.resource::<Assets<StandardMaterial>>();
        let skin = world.resource::<Assets<SkinMaterial>>();
        let cloth = world.resource::<Assets<ClothMaterial>>();
        let hair = world.resource::<Assets<HairMaterial>>();
        let bases = standard
            .iter()
            .map(|(_, m)| m)
            .chain(skin.iter().map(|(_, m)| &m.base))
            .chain(cloth.iter().map(|(_, m)| &m.base))
            .chain(hair.iter().map(|(_, m)| &m.base));
        let mut data_maps = 0;
        for base in bases {
            for handle in [
                &base.metallic_roughness_texture,
                &base.occlusion_texture,
                &base.normal_map_texture,
            ]
            .into_iter()
            .flatten()
            {
                let image = images.get(handle).expect("the map is there");
                assert_eq!(
                    image.texture_descriptor.format,
                    TextureFormat::Rgba8Unorm,
                    "a data map is stored as data"
                );
                data_maps += 1;
            }
        }
        assert!(data_maps > 4, "{data_maps} data maps");
        // Every map is uploaded with the cook's bytes, levels and colour space as they are.
        let cooked: Vec<&CookedImage> = drawn.images.iter().collect();
        for (_, image) in images.iter() {
            let data = image.data.as_ref().expect("the texels are there");
            let from = cooked
                .iter()
                .find(|cooked| cooked.data == *data)
                .expect("each map is one the cook made, byte for byte");
            assert_eq!(
                image.texture_descriptor.format.is_srgb(),
                from.srgb,
                "a map keeps its colour space"
            );
            assert_eq!(image.texture_descriptor.mip_level_count, from.mip_levels);
        }
    }
}
