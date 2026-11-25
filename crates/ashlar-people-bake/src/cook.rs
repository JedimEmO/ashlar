//! Cooking a person: making them once, in a world nobody draws, and writing down what was made.
//!
//! [`PeopleWorkshop::spawn`] already knows how a person is put together: which mesh gets
//! which material, which maps a material reads, what is skinned and what hangs from a
//! bone. Cooking does not repeat any of that. It runs the same spawn into an empty world
//! and reads the result back, entity by entity and asset by asset, into a
//! [`CookedPerson`]. A change to how a person is spawned is a change to the cooked file
//! with no second place to make it.

use std::collections::HashMap;

use ashlar_people::{
    CharacterSpec, EvalError,
    cooked::{
        CookedAlpha, CookedAttach, CookedBone, CookedImage, CookedMaterial, CookedMesh,
        CookedMorph, CookedPart, CookedPerson, CookedSocket, CookedStandard, MapEncoding,
        MaterialKind, PartRole,
    },
};
use ashlar_people_anim::{Motion, Retarget, retarget};
use ashlar_people_bevy::{
    AshlarPerson, BoneRestPose, ClothMaterial, EyeMaterial, HairMaterial, PersonRig, SkinMaterial,
    ThinShadows, casts_thin_shadow, cooked_clip,
};
use ashlar_people_skin::HairStyle;
use ashlar_people_wardrobe::WardrobeSpec;
use bevy::{
    asset::UntypedAssetId,
    ecs::world::CommandQueue,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler},
    light::NotShadowCaster,
    mesh::{
        Indices, VertexAttributeValues,
        morph::MeshMorphWeights,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
    render::render_resource::{Face, TextureFormat},
};
use thiserror::Error;

use crate::{CharacterMaterialStores, PeopleWorkshop, SimulatedCloth, SpawnedCharacter};

/// Why a person was not cooked.
#[derive(Debug, Error)]
pub enum CookError {
    /// The body or the clothes could not be made from the recipe.
    #[error("the person was not made: {0}")]
    Make(#[from] EvalError),
    /// Something the spawn made is not something a cooked person can hold.
    #[error("`{part}` cannot be cooked: {why}")]
    Part {
        /// The name of the entity or asset.
        part: String,
        /// What is wrong with it.
        why: String,
    },
}

fn refuse(part: impl Into<String>, why: impl Into<String>) -> CookError {
    CookError::Part {
        part: part.into(),
        why: why.into(),
    }
}

impl PeopleWorkshop {
    /// Makes the person a recipe describes and returns them cooked, with each take
    /// retargeted onto their skeleton as a clip.
    ///
    /// # Errors
    ///
    /// A [`CookError`] when the recipe does not evaluate, or when the workshop's detail
    /// asks for something a cooked person does not hold, which today is simulated cloth.
    pub fn cook(
        &self,
        spec: &CharacterSpec,
        hair: HairStyle,
        wardrobe: &WardrobeSpec,
        takes: &[(Retarget, &Motion)],
    ) -> Result<CookedPerson, CookError> {
        let (world, spawned) = self.make(spec, hair, wardrobe)?;
        let mut cooked = capture(&world, &spawned)?;
        if self.detail().near_parts {
            for part in &mut cooked.parts {
                part.visible_to = near_only(&part.name);
            }
        }
        if let Some(rig) = world.get::<PersonRig>(spawned.root) {
            for (how, motion) in takes {
                if let Some(clip) = retarget(motion, &rig.0, how) {
                    cooked.clips.push(cooked_clip(&clip));
                }
            }
        }
        Ok(cooked)
    }
}

impl PeopleWorkshop {
    /// Spawns the person into a world of their own, with the asset stores as resources.
    fn make(
        &self,
        spec: &CharacterSpec,
        hair: HairStyle,
        wardrobe: &WardrobeSpec,
    ) -> Result<(World, SpawnedCharacter), CookError> {
        let mut world = World::new();
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut standard = Assets::<StandardMaterial>::default();
        let mut skin = Assets::<SkinMaterial>::default();
        let mut hair_materials = Assets::<HairMaterial>::default();
        let mut eye = Assets::<EyeMaterial>::default();
        let mut cloth = Assets::<ClothMaterial>::default();
        let mut inverse_bindposes = Assets::<SkinnedMeshInverseBindposes>::default();
        let mut queue = CommandQueue::default();
        let spawned = {
            let mut commands = Commands::new(&mut queue, &world);
            let mut stores = CharacterMaterialStores {
                meshes: &mut meshes,
                images: &mut images,
                standard: &mut standard,
                skin: &mut skin,
                hair: &mut hair_materials,
                eye: &mut eye,
                cloth: &mut cloth,
                inverse_bindposes: &mut inverse_bindposes,
            };
            self.spawn(
                &mut commands,
                &mut stores,
                spec,
                hair,
                wardrobe,
                Transform::IDENTITY,
            )?
        };
        queue.apply(&mut world);
        world.insert_resource(meshes);
        world.insert_resource(images);
        world.insert_resource(standard);
        world.insert_resource(skin);
        world.insert_resource(hair_materials);
        world.insert_resource(eye);
        world.insert_resource(cloth);
        world.insert_resource(inverse_bindposes);

        Ok((world, spawned))
    }
}

/// How far off a part of that name is still worth a draw, in metres, or `None` for a
/// part that is drawn at any distance.
///
/// Lashes, brows, the tear line and the mouth's inside are a few pixels at ten metres.
/// Buttons, buckles and laces last a little longer. Hair cards are a third of a
/// person's triangles, and past thirty metres the hair's volume under them reads the same.
#[must_use]
pub fn near_only(name: &str) -> Option<f32> {
    let any = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if any(&["eyelashes", "tear", "eyebrows", "teeth", "tongue"]) {
        Some(12.0)
    } else if any(&["fasteners", "buckle", "laces", "binding", "stud", "band"]) {
        Some(22.0)
    } else if any(&["cards"]) {
        Some(30.0)
    } else {
        None
    }
}

/// What has been written down so far, and where each asset went.
#[derive(Default)]
struct Capture {
    person: Written,
    meshes: HashMap<AssetId<Mesh>, u32>,
    images: HashMap<AssetId<Image>, u32>,
    materials: HashMap<UntypedAssetId, u32>,
}

#[derive(Default)]
struct Written {
    parts: Vec<CookedPart>,
    meshes: Vec<CookedMesh>,
    materials: Vec<CookedMaterial>,
    images: Vec<CookedImage>,
}

fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// Reads a spawned person back out of `world`.
///
/// # Errors
///
/// A [`CookError`] naming the first part that a cooked person cannot hold.
pub fn capture(world: &World, spawned: &SpawnedCharacter) -> Result<CookedPerson, CookError> {
    let root = spawned.root;
    let person = world
        .get::<AshlarPerson>(root)
        .ok_or_else(|| refuse("root", "it carries no AshlarPerson"))?;
    let joints = &spawned.joints;
    let (bones, sockets) = skeleton(world, joints, person)?;
    let parent_bone = |entity: Entity| parent_bone(world, joints, entity);

    let thin = world.get::<ThinShadows>(root).is_some();
    let mut capture = Capture::default();
    let mut inverse_bindposes = None;
    let mut pending = vec![root];
    while let Some(entity) = pending.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            // Reversed, so parts come out in the order they were spawned.
            pending.extend(children.iter().rev());
        }
        let Some(mesh) = world.get::<Mesh3d>(entity) else {
            continue;
        };
        let name = world
            .get::<Name>(entity)
            .map_or("part", Name::as_str)
            .to_owned();
        if world.get::<SimulatedCloth>(entity).is_some() {
            return Err(refuse(
                &name,
                "it is simulated cloth; cook with a detail whose `cloth` is off",
            ));
        }
        let attach = if let Some(skin) = world.get::<SkinnedMesh>(entity) {
            if skin.joints != *joints {
                return Err(refuse(
                    &name,
                    "its skin's joints are not the person's bones in order",
                ));
            }
            inverse_bindposes.get_or_insert_with(|| skin.inverse_bindposes.clone());
            CookedAttach::Skin
        } else {
            let (Some(bone), Some(transform)) =
                (parent_bone(entity), world.get::<Transform>(entity))
            else {
                return Err(refuse(&name, "it is neither skinned nor hung from a bone"));
            };
            CookedAttach::Bone {
                bone,
                translation: transform.translation.to_array(),
                rotation: transform.rotation.to_array(),
                scale: transform.scale.to_array(),
            }
        };
        let mesh = capture.mesh(world, &name, &mesh.0)?;
        let material = capture.material_on(world, &name, entity)?;
        let morph_weights = match world.get::<MeshMorphWeights>(entity) {
            Some(MeshMorphWeights::Value { weights }) => {
                u16::try_from(weights.len()).unwrap_or(u16::MAX)
            }
            Some(MeshMorphWeights::Reference(_)) => {
                return Err(refuse(&name, "its morph weights are another entity's"));
            }
            None => 0,
        };
        let casts_shadows =
            (!thin || casts_thin_shadow(&name)) && world.get::<NotShadowCaster>(entity).is_none();
        capture.person.parts.push(CookedPart {
            role: if entity == person.body_entity {
                PartRole::Body
            } else if Some(entity) == person.eyelash_entity {
                PartRole::Lashes
            } else {
                PartRole::Other
            },
            name,
            mesh,
            material,
            attach,
            casts_shadows,
            visible_to: None,
            morph_weights,
        });
    }

    let inverse_bindposes = inverse_bindposes
        .and_then(|handle| {
            world
                .resource::<Assets<SkinnedMeshInverseBindposes>>()
                .get(&handle)
        })
        .map(|poses| poses.iter().map(Mat4::to_cols_array).collect())
        .ok_or_else(|| refuse("skin", "no part of the person is skinned"))?;

    Ok(CookedPerson {
        bones,
        inverse_bindposes,
        sockets,
        parts: capture.person.parts,
        meshes: capture.person.meshes,
        materials: capture.person.materials,
        images: capture.person.images,
        morph_names: person.morph_names.clone(),
        clips: Vec::new(),
    })
}

/// The bone `entity` hangs from, as an index into the person's bones.
fn parent_bone(world: &World, joints: &[Entity], entity: Entity) -> Option<u16> {
    let parent = world.get::<ChildOf>(entity)?.parent();
    let index = joints.iter().position(|joint| *joint == parent)?;
    u16::try_from(index).ok()
}

/// The bones and the sockets of a spawned person.
fn skeleton(
    world: &World,
    joints: &[Entity],
    person: &AshlarPerson,
) -> Result<(Vec<CookedBone>, Vec<CookedSocket>), CookError> {
    let parent_bone = |entity: Entity| parent_bone(world, joints, entity);

    let mut bones = Vec::with_capacity(joints.len());
    for &joint in joints {
        let name = world
            .get::<Name>(joint)
            .map_or("bone", Name::as_str)
            .to_owned();
        let rest = world
            .get::<BoneRestPose>(joint)
            .ok_or_else(|| refuse(&name, "the bone has no rest pose"))?;
        bones.push(CookedBone {
            parent: parent_bone(joint),
            translation: rest.translation.to_array(),
            rotation: rest.rotation.to_array(),
            relaxed: rest.relaxed.to_array(),
            relaxed_offset: rest.relaxed_offset.to_array(),
            name,
        });
    }

    let mut sockets = Vec::new();
    for (&id, &entity) in &person.socket_entities {
        let (Some(bone), Some(transform)) = (parent_bone(entity), world.get::<Transform>(entity))
        else {
            return Err(refuse(id.node_name(), "the socket hangs from no bone"));
        };
        sockets.push(CookedSocket {
            id,
            bone,
            translation: transform.translation.to_array(),
            rotation: transform.rotation.to_array(),
        });
    }
    Ok((bones, sockets))
}

impl Capture {
    fn mesh(&mut self, world: &World, part: &str, handle: &Handle<Mesh>) -> Result<u32, CookError> {
        if let Some(index) = self.meshes.get(&handle.id()) {
            return Ok(*index);
        }
        let mesh = world
            .resource::<Assets<Mesh>>()
            .get(handle)
            .ok_or_else(|| refuse(part, "its mesh is not in the store"))?;
        let cooked = cooked_mesh(part, mesh)?;
        let index = count(self.person.meshes.len());
        self.person.meshes.push(cooked);
        self.meshes.insert(handle.id(), index);
        Ok(index)
    }

    fn image(
        &mut self,
        world: &World,
        part: &str,
        handle: Option<&Handle<Image>>,
    ) -> Result<Option<u32>, CookError> {
        let Some(handle) = handle else {
            return Ok(None);
        };
        if let Some(index) = self.images.get(&handle.id()) {
            return Ok(Some(*index));
        }
        let image = world
            .resource::<Assets<Image>>()
            .get(handle)
            .ok_or_else(|| refuse(part, "one of its maps is not in the store"))?;
        let cooked = cooked_image(part, image)?;
        let index = count(self.person.images.len());
        self.person.images.push(cooked);
        self.images.insert(handle.id(), index);
        Ok(Some(index))
    }

    /// The material on `entity`, whichever of the five kinds it is.
    fn material_on(&mut self, world: &World, part: &str, entity: Entity) -> Result<u32, CookError> {
        macro_rules! extended {
            ($material:ty, $kind:expr) => {
                if let Some(handle) = world.get::<MeshMaterial3d<$material>>(entity) {
                    let id = handle.0.id().untyped();
                    if let Some(index) = self.materials.get(&id) {
                        return Ok(*index);
                    }
                    let material = world
                        .resource::<Assets<$material>>()
                        .get(&handle.0)
                        .ok_or_else(|| refuse(part, "its material is not in the store"))?;
                    #[allow(
                        clippy::redundant_closure_call,
                        reason = "one macro, five shapes of closure"
                    )]
                    let kind: MaterialKind = ($kind)(&material.extension);
                    let base = self.standard(world, part, &material.base)?;
                    return Ok(self.push_material(id, CookedMaterial { kind, base }));
                }
            };
        }
        if let Some(handle) = world.get::<MeshMaterial3d<StandardMaterial>>(entity) {
            let id = handle.0.id().untyped();
            if let Some(index) = self.materials.get(&id) {
                return Ok(*index);
            }
            let material = world
                .resource::<Assets<StandardMaterial>>()
                .get(&handle.0)
                .ok_or_else(|| refuse(part, "its material is not in the store"))?;
            let base = self.standard(world, part, material)?;
            return Ok(self.push_material(
                id,
                CookedMaterial {
                    kind: MaterialKind::Standard,
                    base,
                },
            ));
        }
        extended!(
            SkinMaterial,
            |extension: &ashlar_people_bevy::SkinExtension| {
                MaterialKind::Skin {
                    params: extension.params.to_array(),
                }
            }
        );
        extended!(
            HairMaterial,
            |extension: &ashlar_people_bevy::HairExtension| {
                MaterialKind::Hair {
                    params: extension.params.to_array(),
                    tint: extension.tint.to_array(),
                }
            }
        );
        extended!(
            EyeMaterial,
            |extension: &ashlar_people_bevy::EyeExtension| {
                MaterialKind::Eye {
                    params: extension.params.to_array(),
                }
            }
        );
        extended!(
            ClothMaterial,
            |extension: &ashlar_people_bevy::ClothExtension| {
                MaterialKind::Cloth {
                    params: extension.params.to_array(),
                }
            }
        );
        Err(refuse(part, "it has none of the people's materials"))
    }

    fn push_material(&mut self, id: UntypedAssetId, material: CookedMaterial) -> u32 {
        let index = count(self.person.materials.len());
        self.person.materials.push(material);
        self.materials.insert(id, index);
        index
    }

    fn standard(
        &mut self,
        world: &World,
        part: &str,
        material: &StandardMaterial,
    ) -> Result<CookedStandard, CookError> {
        Ok(CookedStandard {
            base_color: material.base_color.to_linear().to_f32_array(),
            base_color_texture: self.image(world, part, material.base_color_texture.as_ref())?,
            emissive: material.emissive.to_f32_array(),
            emissive_texture: self.image(world, part, material.emissive_texture.as_ref())?,
            perceptual_roughness: material.perceptual_roughness,
            metallic: material.metallic,
            metallic_roughness_texture: self.image(
                world,
                part,
                material.metallic_roughness_texture.as_ref(),
            )?,
            reflectance: material.reflectance,
            specular_tint: material.specular_tint.to_linear().to_f32_array(),
            diffuse_transmission: material.diffuse_transmission,
            specular_transmission: material.specular_transmission,
            thickness: material.thickness,
            ior: material.ior,
            attenuation_distance: material.attenuation_distance,
            attenuation_color: material.attenuation_color.to_linear().to_f32_array(),
            normal_map_texture: self.image(world, part, material.normal_map_texture.as_ref())?,
            flip_normal_map_y: material.flip_normal_map_y,
            occlusion_texture: self.image(world, part, material.occlusion_texture.as_ref())?,
            clearcoat: material.clearcoat,
            clearcoat_perceptual_roughness: material.clearcoat_perceptual_roughness,
            anisotropy_strength: material.anisotropy_strength,
            anisotropy_rotation: material.anisotropy_rotation,
            double_sided: material.double_sided,
            cull: match material.cull_mode {
                None => 0,
                Some(Face::Front) => 1,
                Some(Face::Back) => 2,
            },
            unlit: material.unlit,
            fog_enabled: material.fog_enabled,
            alpha: match material.alpha_mode {
                AlphaMode::Opaque => CookedAlpha::Opaque,
                AlphaMode::Mask(cutoff) => CookedAlpha::Mask(cutoff),
                AlphaMode::Blend => CookedAlpha::Blend,
                AlphaMode::Premultiplied => CookedAlpha::Premultiplied,
                AlphaMode::AlphaToCoverage => CookedAlpha::AlphaToCoverage,
                AlphaMode::Add => CookedAlpha::Add,
                AlphaMode::Multiply => CookedAlpha::Multiply,
            },
            depth_bias: material.depth_bias,
            uv_transform: material.uv_transform.to_cols_array(),
        })
    }
}

fn cooked_image(part: &str, image: &Image) -> Result<CookedImage, CookError> {
    let srgb = match image.texture_descriptor.format {
        TextureFormat::Rgba8UnormSrgb => true,
        TextureFormat::Rgba8Unorm => false,
        other => return Err(refuse(part, format!("a map is {other:?}, not 8-bit RGBA"))),
    };
    let data = image
        .data
        .clone()
        .ok_or_else(|| refuse(part, "a map has no pixels"))?;
    let (repeat_u, repeat_v, filtered, anisotropy) = match &image.sampler {
        ImageSampler::Descriptor(sampler) => (
            sampler.address_mode_u == ImageAddressMode::Repeat,
            sampler.address_mode_v == ImageAddressMode::Repeat,
            sampler.mag_filter == ImageFilterMode::Linear,
            sampler.anisotropy_clamp,
        ),
        ImageSampler::Default => (false, false, true, 1),
    };
    Ok(CookedImage {
        width: image.texture_descriptor.size.width,
        height: image.texture_descriptor.size.height,
        srgb,
        mip_levels: image.texture_descriptor.mip_level_count,
        encoding: MapEncoding::Rgba8,
        data,
        repeat_u,
        repeat_v,
        filtered,
        anisotropy,
    })
}

fn cooked_mesh(part: &str, mesh: &Mesh) -> Result<CookedMesh, CookError> {
    let mut cooked = CookedMesh::default();
    for (attribute, values) in mesh.attributes() {
        let id = attribute.id;
        match values {
            VertexAttributeValues::Float32x3(v) if id == Mesh::ATTRIBUTE_POSITION.id => {
                cooked.positions.clone_from(v);
            }
            VertexAttributeValues::Float32x3(v) if id == Mesh::ATTRIBUTE_NORMAL.id => {
                cooked.normals.clone_from(v);
            }
            VertexAttributeValues::Float32x4(v) if id == Mesh::ATTRIBUTE_TANGENT.id => {
                cooked.tangents.clone_from(v);
            }
            VertexAttributeValues::Float32x2(v) if id == Mesh::ATTRIBUTE_UV_0.id => {
                cooked.uvs.clone_from(v);
            }
            VertexAttributeValues::Float32x4(v) if id == Mesh::ATTRIBUTE_COLOR.id => {
                cooked.colors.clone_from(v);
            }
            VertexAttributeValues::Uint16x4(v) if id == Mesh::ATTRIBUTE_JOINT_INDEX.id => {
                cooked.joint_indices.clone_from(v);
            }
            VertexAttributeValues::Float32x4(v) if id == Mesh::ATTRIBUTE_JOINT_WEIGHT.id => {
                cooked.joint_weights.clone_from(v);
            }
            _ => {
                return Err(refuse(
                    part,
                    format!(
                        "its mesh has `{}`, which a cooked mesh does not hold",
                        attribute.name
                    ),
                ));
            }
        }
    }
    cooked.indices = match mesh.indices() {
        Some(Indices::U32(indices)) => indices.clone(),
        Some(Indices::U16(indices)) => indices.iter().map(|index| u32::from(*index)).collect(),
        None => return Err(refuse(part, "its mesh has no indices")),
    };
    if let Some(targets) = mesh.morph_targets() {
        let vertices = cooked.positions.len().max(1);
        let names = mesh.morph_target_names().unwrap_or(&[]);
        for (index, target) in targets.chunks(vertices).enumerate() {
            cooked.morphs.push(CookedMorph {
                name: names.get(index).cloned().unwrap_or_default(),
                positions: target
                    .iter()
                    .map(|vertex| vertex.position.to_array())
                    .collect(),
                normals: target
                    .iter()
                    .map(|vertex| vertex.normal.to_array())
                    .collect(),
            });
        }
    }
    Ok(cooked)
}

#[cfg(test)]
mod tests {
    use ashlar_people::{build_synthetic_pack, cooked::CookedPerson};
    use ashlar_people_bevy::{
        AshlarPeoplePlugin, PeopleStores, PersonAnimation, PersonClips, spawn_cooked, standard_of,
    };
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::PeopleDetail;

    fn workshop() -> PeopleWorkshop {
        let detail = PeopleDetail {
            skin: 64,
            eye: 32,
            hair: 32,
            cards: 32,
            garments: 32,
            ..PeopleDetail::STREET
        };
        PeopleWorkshop::new(build_synthetic_pack(), detail)
    }

    fn cooked() -> CookedPerson {
        workshop()
            .cook(
                &CharacterSpec::default(),
                HairStyle::default(),
                &WardrobeSpec::default(),
                &[],
            )
            .expect("the default person cooks")
    }

    #[test]
    fn a_cooked_person_has_what_the_spawn_made() {
        let person = cooked();
        person.check().expect("every index points at something");
        assert!(person.bones.len() > 20, "{} bones", person.bones.len());
        assert_eq!(person.inverse_bindposes.len(), person.bones.len());
        let body = person
            .parts
            .iter()
            .find(|part| part.role == PartRole::Body)
            .expect("a body");
        assert_eq!(body.attach, CookedAttach::Skin);
        assert!(matches!(
            person.materials[body.material as usize].kind,
            MaterialKind::Skin { .. }
        ));
        let mesh = &person.meshes[body.mesh as usize];
        assert_eq!(mesh.joint_indices.len(), mesh.positions.len());
        assert_eq!(near_only("human_eyelashes"), Some(12.0));
        assert_eq!(near_only("human_hair_cards"), Some(30.0));
        for part in &person.parts {
            assert_eq!(part.visible_to, near_only(&part.name), "{}", part.name);
        }
        assert_eq!(body.visible_to, None, "and the body at any distance");
        assert!(
            person.parts.iter().any(|part| !part.casts_shadows),
            "street detail leaves the small parts out of the shadow passes"
        );
        assert!(
            person
                .parts
                .iter()
                .filter(|part| part.casts_shadows)
                .count()
                > 2,
            "the body and the garments still cast"
        );
    }

    #[test]
    fn a_cooked_person_survives_its_file() {
        let person = cooked();
        let bytes = person.to_bytes().expect("it encodes");
        assert_eq!(
            CookedPerson::from_bytes(&bytes).expect("it decodes"),
            person
        );
    }

    #[test]
    fn simulated_cloth_is_refused_by_name() {
        let workshop = PeopleWorkshop::new(
            build_synthetic_pack(),
            PeopleDetail {
                skin: 64,
                eye: 32,
                hair: 32,
                cards: 32,
                garments: 32,
                cloth: true,
                ..PeopleDetail::STREET
            },
        );
        let error = workshop
            .cook(
                &CharacterSpec::default(),
                HairStyle::default(),
                &WardrobeSpec::default(),
                &[],
            )
            .expect_err("a ranger's skirt is simulated");
        assert!(error.to_string().contains("simulated cloth"), "{error}");
    }

    /// The standard material with everything a cooked one does not carry by handle taken
    /// out, and its colours in the one form the file holds.
    fn bare(mut material: StandardMaterial) -> StandardMaterial {
        material.base_color = Color::LinearRgba(material.base_color.to_linear());
        material.specular_tint = Color::LinearRgba(material.specular_tint.to_linear());
        material.attenuation_color = Color::LinearRgba(material.attenuation_color.to_linear());
        material.base_color_texture = None;
        material.emissive_texture = None;
        material.metallic_roughness_texture = None;
        material.normal_map_texture = None;
        material.occlusion_texture = None;
        material
    }

    #[test]
    fn no_value_a_part_sets_on_its_material_is_lost() {
        let (world, _) = workshop()
            .make(
                &CharacterSpec::default(),
                HairStyle::default(),
                &WardrobeSpec::default(),
            )
            .expect("the default person is made");
        let mut bases: Vec<StandardMaterial> = world
            .resource::<Assets<StandardMaterial>>()
            .iter()
            .map(|(_, material)| material.clone())
            .collect();
        bases.extend(
            world
                .resource::<Assets<SkinMaterial>>()
                .iter()
                .map(|(_, m)| m.base.clone()),
        );
        bases.extend(
            world
                .resource::<Assets<HairMaterial>>()
                .iter()
                .map(|(_, m)| m.base.clone()),
        );
        bases.extend(
            world
                .resource::<Assets<EyeMaterial>>()
                .iter()
                .map(|(_, m)| m.base.clone()),
        );
        bases.extend(
            world
                .resource::<Assets<ClothMaterial>>()
                .iter()
                .map(|(_, m)| m.base.clone()),
        );
        assert!(bases.len() > 4, "{} materials", bases.len());
        let mut capture = Capture::default();
        for material in bases {
            let cooked = capture
                .standard(&world, "material", &material)
                .expect("it cooks");
            let back = bare(standard_of(&cooked, &[]));
            assert_eq!(format!("{back:?}"), format!("{:?}", bare(material)));
        }
    }

    #[test]
    fn a_cooked_person_spawns_with_every_part_and_clip_ready_to_play() {
        let person = cooked();
        let parts = person.parts.len();
        let bones = person.bones.len();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            bevy::image::ImagePlugin::default(),
            bevy::mesh::MeshPlugin,
        ));
        app.init_asset::<StandardMaterial>()
            .init_asset::<SkinMaterial>()
            .init_asset::<HairMaterial>()
            .init_asset::<EyeMaterial>()
            .init_asset::<ClothMaterial>()
            .init_asset::<SkinnedMeshInverseBindposes>();
        let _ = AshlarPeoplePlugin;
        let root = app
            .world_mut()
            .spawn((Transform::IDENTITY, Visibility::default()))
            .id();
        app.world_mut()
            .run_system_once(move |mut commands: Commands, mut stores: PeopleStores| {
                spawn_cooked(&mut commands, &mut stores, &person, root);
            })
            .expect("the spawn runs");
        let world = app.world_mut();
        assert!(world.get::<AshlarPerson>(root).is_some());
        assert!(world.get::<PersonClips>(root).is_some());
        assert!(world.get::<PersonAnimation>(root).is_some());
        let mut drawn = world.query::<&Mesh3d>();
        assert_eq!(drawn.iter(world).count(), parts);
        let mut posed = world.query::<&BoneRestPose>();
        assert_eq!(posed.iter(world).count(), bones);
        let mut skinned = world.query::<&SkinnedMesh>();
        assert!(skinned.iter(world).all(|skin| skin.joints.len() == bones));
    }
}
