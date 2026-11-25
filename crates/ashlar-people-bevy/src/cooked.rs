//! Loading and spawning a cooked person.
//!
//! A content step writes a person to a `.person` file. Put a [`PersonFile`] on an entity
//! with a transform, and when the file has loaded the person is spawned under it:
//! skeleton, parts, materials and clips. The entity then carries [`AshlarPerson`],
//! [`PersonClips`] and a [`PersonAnimation`] to drive.

use std::collections::BTreeMap;

use ashlar_people::{
    SocketId,
    cooked::{
        COOKED_EXTENSION, CookedAlpha, CookedAttach, CookedClip, CookedError, CookedImage,
        CookedMaterial, CookedMesh, CookedPerson, CookedStandard, MapEncoding, MaterialKind,
        PartRole,
    },
};
use ashlar_people_anim::{Clip, ClipSet, Pose};
use bevy::{
    asset::{AssetLoader, LoadContext, RenderAssetUsages, io::Reader},
    camera::visibility::VisibilityRange,
    ecs::system::SystemParam,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    light::NotShadowCaster,
    math::Affine2,
    mesh::{
        Indices, PrimitiveTopology, VertexAttributeValues,
        morph::{MeshMorphWeights, MorphAttributes},
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    pbr::ExtendedMaterial,
    prelude::*,
    render::render_resource::{Extent3d, Face, TextureDimension, TextureFormat},
};

use crate::{
    AshlarPerson, BoneRestPose, ClothExtension, ClothMaterial, EyeExtension, EyeMaterial,
    HairExtension, HairMaterial, PersonAnimation, PersonClips, SkinExtension, SkinMaterial,
    known_bone_name,
};

/// A cooked person as a Bevy asset.
#[derive(Asset, TypePath, Debug)]
pub struct PersonAsset(pub CookedPerson);

/// Reads `.person` files.
#[derive(Default, TypePath)]
pub struct PersonLoader;

impl AssetLoader for PersonLoader {
    type Asset = PersonAsset;
    type Settings = ();
    type Error = PersonLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        _context: &mut LoadContext<'_>,
    ) -> Result<PersonAsset, PersonLoadError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        Ok(PersonAsset(CookedPerson::from_bytes(&bytes)?))
    }

    fn extensions(&self) -> &[&str] {
        &[COOKED_EXTENSION]
    }
}

/// Why a `.person` file did not load.
#[derive(Debug, thiserror::Error)]
pub enum PersonLoadError {
    /// The file could not be read.
    #[error("the person's file did not read: {0}")]
    Io(#[from] std::io::Error),
    /// The file is not a cooked person this reader takes.
    #[error(transparent)]
    Cooked(#[from] CookedError),
}

/// A person to spawn from a cooked file, on an entity with a transform.
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct PersonFile(pub Handle<PersonAsset>);

/// On a [`PersonFile`] entity once its person has been spawned under it.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PersonSpawned;

/// On a [`PersonFile`] entity whose file did not load.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PersonFailed;

/// Every asset store a person's meshes, maps and materials go into, as one system parameter.
#[derive(SystemParam)]
pub struct PeopleStores<'w> {
    /// Meshes.
    pub meshes: ResMut<'w, Assets<Mesh>>,
    /// Maps.
    pub images: ResMut<'w, Assets<Image>>,
    /// Standard materials.
    pub standard: ResMut<'w, Assets<StandardMaterial>>,
    /// Skin materials.
    pub skin: ResMut<'w, Assets<SkinMaterial>>,
    /// Hair materials.
    pub hair: ResMut<'w, Assets<HairMaterial>>,
    /// Eye materials.
    pub eye: ResMut<'w, Assets<EyeMaterial>>,
    /// Cloth materials.
    pub cloth: ResMut<'w, Assets<ClothMaterial>>,
    /// Inverse bind poses.
    pub inverse_bindposes: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
}

/// Spawns each [`PersonFile`] whose file has loaded, and marks the ones whose file failed.
pub(crate) fn spawn_loaded_people(
    mut commands: Commands,
    waiting: Query<(Entity, &PersonFile), (Without<PersonSpawned>, Without<PersonFailed>)>,
    people: Res<Assets<PersonAsset>>,
    server: Res<AssetServer>,
    mut stores: PeopleStores,
) {
    for (entity, file) in &waiting {
        if let Some(person) = people.get(&file.0) {
            spawn_cooked(&mut commands, &mut stores, &person.0, entity);
            commands.entity(entity).insert(PersonSpawned);
        } else if server.load_state(&file.0).is_failed() {
            warn!("a person's file did not load: {:?}", file.0.path());
            commands.entity(entity).insert(PersonFailed);
        }
    }
}

/// A handle to one of the people's materials, whichever shader it is.
enum AnyMaterial {
    Standard(Handle<StandardMaterial>),
    Skin(Handle<SkinMaterial>),
    Hair(Handle<HairMaterial>),
    Eye(Handle<EyeMaterial>),
    Cloth(Handle<ClothMaterial>),
}

/// Spawns a cooked person as children of `root`, and puts [`AshlarPerson`],
/// [`PersonClips`] and a [`PersonAnimation`] on `root`.
///
/// `person` must have passed [`CookedPerson::check`], which reading it from a file does.
pub fn spawn_cooked(
    commands: &mut Commands,
    stores: &mut PeopleStores,
    person: &CookedPerson,
    root: Entity,
) {
    let images: Vec<Handle<Image>> = person
        .images
        .iter()
        .map(|image| stores.images.add(image_of(image)))
        .collect();
    let materials: Vec<AnyMaterial> = person
        .materials
        .iter()
        .map(|material| material_of(material, &images, stores))
        .collect();
    let meshes: Vec<Handle<Mesh>> = person
        .meshes
        .iter()
        .map(|mesh| stores.meshes.add(mesh_of(mesh)))
        .collect();
    let inverse_bindposes = stores
        .inverse_bindposes
        .add(SkinnedMeshInverseBindposes::from(
            person
                .inverse_bindposes
                .iter()
                .map(Mat4::from_cols_array)
                .collect::<Vec<_>>(),
        ));

    let (joints, bone_entities) = spawn_bones(commands, person, root);
    let socket_entities = spawn_sockets(commands, person, &joints);
    let drawn = Drawn {
        meshes: &meshes,
        materials: &materials,
        inverse_bindposes: &inverse_bindposes,
        joints: &joints,
    };
    let (body_entity, eyelash_entity) = spawn_parts(commands, person, root, &drawn);

    let mut clips = ClipSet::default();
    for clip in person.clips.iter().filter_map(clip_of) {
        clips.insert(clip);
    }
    let mut root = commands.entity(root);
    root.insert((PersonClips(clips), PersonAnimation::default()));
    if let Some(body_entity) = body_entity {
        root.insert(AshlarPerson {
            bone_entities,
            socket_entities,
            body_entity,
            eyelash_entity,
            morph_names: person.morph_names.clone(),
        });
    }
}

/// The skeleton, as children of `root`: the bones in order, and each by its name.
fn spawn_bones(
    commands: &mut Commands,
    person: &CookedPerson,
    root: Entity,
) -> (Vec<Entity>, BTreeMap<String, Entity>) {
    let mut joints = Vec::with_capacity(person.bones.len());
    let mut bone_entities = BTreeMap::new();
    for (index, bone) in person.bones.iter().enumerate() {
        let translation = Vec3::from_array(bone.translation);
        let rotation = Quat::from_array(bone.rotation);
        let entity = commands
            .spawn((
                Name::new(bone.name.clone()),
                Transform {
                    translation,
                    rotation,
                    scale: Vec3::ONE,
                },
                Visibility::default(),
                BoneRestPose {
                    name: known_bone_name(&bone.name),
                    translation,
                    rotation,
                    index,
                    relaxed: Quat::from_array(bone.relaxed),
                    relaxed_offset: Vec3::from_array(bone.relaxed_offset),
                },
            ))
            .id();
        let parent = bone
            .parent
            .and_then(|parent| joints.get(usize::from(parent)).copied())
            .unwrap_or(root);
        commands.entity(parent).add_child(entity);
        bone_entities.insert(bone.name.clone(), entity);
        joints.push(entity);
    }
    (joints, bone_entities)
}

fn spawn_sockets(
    commands: &mut Commands,
    person: &CookedPerson,
    joints: &[Entity],
) -> BTreeMap<SocketId, Entity> {
    let mut socket_entities = BTreeMap::new();
    for socket in &person.sockets {
        let entity = commands
            .spawn((
                Name::new(socket.id.node_name()),
                Transform {
                    translation: Vec3::from_array(socket.translation),
                    rotation: Quat::from_array(socket.rotation),
                    scale: Vec3::ONE,
                },
                Visibility::default(),
            ))
            .id();
        commands
            .entity(joints[usize::from(socket.bone)])
            .add_child(entity);
        socket_entities.insert(socket.id, entity);
    }
    socket_entities
}

/// What the parts are drawn with and skinned to.
struct Drawn<'a> {
    meshes: &'a [Handle<Mesh>],
    materials: &'a [AnyMaterial],
    inverse_bindposes: &'a Handle<SkinnedMeshInverseBindposes>,
    joints: &'a [Entity],
}

/// The parts, and which of them are the body and the lashes.
fn spawn_parts(
    commands: &mut Commands,
    person: &CookedPerson,
    root: Entity,
    drawn: &Drawn,
) -> (Option<Entity>, Option<Entity>) {
    let Drawn {
        meshes,
        materials,
        inverse_bindposes,
        joints,
    } = *drawn;
    let mut body_entity = None;
    let mut eyelash_entity = None;
    for part in &person.parts {
        let mut entity = commands.spawn((
            Name::new(part.name.clone()),
            Mesh3d(meshes[part.mesh as usize].clone()),
        ));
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
        if let Some(distance) = part.visible_to {
            entity.insert(VisibilityRange::abrupt(0.0, distance));
        }
        if part.morph_weights > 0 {
            entity.insert(MeshMorphWeights::Value {
                weights: vec![0.0; usize::from(part.morph_weights)],
            });
        }
        let parent = match part.attach {
            CookedAttach::Skin => {
                entity.insert((
                    Transform::IDENTITY,
                    SkinnedMesh {
                        inverse_bindposes: inverse_bindposes.clone(),
                        joints: joints.to_vec(),
                    },
                ));
                root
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
                joints[usize::from(bone)]
            }
        };
        let entity = entity.id();
        commands.entity(parent).add_child(entity);
        match part.role {
            PartRole::Body => body_entity = Some(entity),
            PartRole::Lashes => eyelash_entity = Some(entity),
            PartRole::Other => {}
        }
    }
    (body_entity, eyelash_entity)
}

/// A cooked clip as one the animation samples, or `None` for a clip with no poses.
#[must_use]
pub fn clip_of(clip: &CookedClip) -> Option<Clip> {
    let bones = usize::from(clip.bones).max(1);
    let frames = clip
        .rotations
        .chunks(bones)
        .zip(&clip.pelvis_offsets)
        .map(|(rotations, offset)| Pose {
            rotations: rotations.iter().copied().map(Quat::from_array).collect(),
            pelvis_offset: Vec3::from_array(*offset),
        })
        .collect();
    Clip::new(clip.name.clone(), frames, clip.speed, clip.looped)
}

/// A clip as the file holds it.
#[must_use]
pub fn cooked_clip(clip: &Clip) -> CookedClip {
    let frames = clip.frames();
    CookedClip {
        name: clip.name.clone(),
        duration: clip.duration,
        speed: clip.speed,
        looped: clip.looped,
        bones: u16::try_from(frames.first().map_or(0, |pose| pose.rotations.len())).unwrap_or(0),
        rotations: frames
            .iter()
            .flat_map(|pose| pose.rotations.iter().map(Quat::to_array))
            .collect(),
        pelvis_offsets: frames
            .iter()
            .map(|pose| pose.pelvis_offset.to_array())
            .collect(),
    }
}

fn image_of(cooked: &CookedImage) -> Image {
    let format = match (cooked.encoding, cooked.srgb) {
        (MapEncoding::Rgba8, true) => TextureFormat::Rgba8UnormSrgb,
        (MapEncoding::Rgba8, false) => TextureFormat::Rgba8Unorm,
        (MapEncoding::Bc7, true) => TextureFormat::Bc7RgbaUnormSrgb,
        (MapEncoding::Bc7, false) => TextureFormat::Bc7RgbaUnorm,
    };
    // `Image::new` wants the first level alone and checks its length; the levels after
    // it go in with the count.
    let (width, height) = cooked.level_size(0);
    let first = cooked
        .encoding
        .level_bytes(width, height)
        .min(cooked.data.len());
    let mut image = Image::new(
        Extent3d {
            width: cooked.width,
            height: cooked.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        cooked.data[..first].to_vec(),
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = cooked.mip_levels.max(1);
    image.data = Some(cooked.data.clone());
    let address = |repeat| {
        if repeat {
            ImageAddressMode::Repeat
        } else {
            ImageAddressMode::ClampToEdge
        }
    };
    let filter = if cooked.filtered {
        ImageFilterMode::Linear
    } else {
        ImageFilterMode::Nearest
    };
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: address(cooked.repeat_u),
        address_mode_v: address(cooked.repeat_v),
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter: filter,
        anisotropy_clamp: cooked.anisotropy.max(1),
        ..default()
    });
    image
}

fn mesh_of(cooked: &CookedMesh) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, cooked.positions.clone());
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, cooked.normals.clone());
    if !cooked.tangents.is_empty() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, cooked.tangents.clone());
    }
    if !cooked.uvs.is_empty() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, cooked.uvs.clone());
    }
    if !cooked.colors.is_empty() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, cooked.colors.clone());
    }
    if !cooked.joint_indices.is_empty() {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(cooked.joint_indices.clone()),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, cooked.joint_weights.clone());
    }
    mesh.insert_indices(Indices::U32(cooked.indices.clone()));
    if !cooked.morphs.is_empty() {
        let vertices = cooked.positions.len();
        let mut packed = Vec::with_capacity(cooked.morphs.len() * vertices);
        for morph in &cooked.morphs {
            for vertex in 0..vertices {
                packed.push(MorphAttributes::new(
                    morph
                        .positions
                        .get(vertex)
                        .copied()
                        .map_or(Vec3::ZERO, Vec3::from_array),
                    morph
                        .normals
                        .get(vertex)
                        .copied()
                        .map_or(Vec3::ZERO, Vec3::from_array),
                    Vec3::ZERO,
                ));
            }
        }
        mesh.set_morph_targets(packed);
        mesh.set_morph_target_names(
            cooked
                .morphs
                .iter()
                .map(|morph| morph.name.clone())
                .collect(),
        );
    }
    mesh
}

fn linear(color: [f32; 4]) -> Color {
    Color::LinearRgba(LinearRgba::new(color[0], color[1], color[2], color[3]))
}

/// A cooked standard material as Bevy's, with its maps looked up in `images`.
#[must_use]
pub fn standard_of(cooked: &CookedStandard, images: &[Handle<Image>]) -> StandardMaterial {
    let image = |index: Option<u32>| index.and_then(|index| images.get(index as usize).cloned());
    let uv = cooked.uv_transform;
    StandardMaterial {
        base_color: linear(cooked.base_color),
        base_color_texture: image(cooked.base_color_texture),
        emissive: LinearRgba::new(
            cooked.emissive[0],
            cooked.emissive[1],
            cooked.emissive[2],
            cooked.emissive[3],
        ),
        emissive_texture: image(cooked.emissive_texture),
        perceptual_roughness: cooked.perceptual_roughness,
        metallic: cooked.metallic,
        metallic_roughness_texture: image(cooked.metallic_roughness_texture),
        reflectance: cooked.reflectance,
        specular_tint: linear(cooked.specular_tint),
        diffuse_transmission: cooked.diffuse_transmission,
        specular_transmission: cooked.specular_transmission,
        thickness: cooked.thickness,
        ior: cooked.ior,
        attenuation_distance: cooked.attenuation_distance,
        attenuation_color: linear(cooked.attenuation_color),
        normal_map_texture: image(cooked.normal_map_texture),
        flip_normal_map_y: cooked.flip_normal_map_y,
        occlusion_texture: image(cooked.occlusion_texture),
        clearcoat: cooked.clearcoat,
        clearcoat_perceptual_roughness: cooked.clearcoat_perceptual_roughness,
        anisotropy_strength: cooked.anisotropy_strength,
        anisotropy_rotation: cooked.anisotropy_rotation,
        double_sided: cooked.double_sided,
        cull_mode: match cooked.cull {
            1 => Some(Face::Front),
            2 => Some(Face::Back),
            _ => None,
        },
        unlit: cooked.unlit,
        fog_enabled: cooked.fog_enabled,
        alpha_mode: match cooked.alpha {
            CookedAlpha::Opaque => AlphaMode::Opaque,
            CookedAlpha::Mask(cutoff) => AlphaMode::Mask(cutoff),
            CookedAlpha::Blend => AlphaMode::Blend,
            CookedAlpha::Premultiplied => AlphaMode::Premultiplied,
            CookedAlpha::AlphaToCoverage => AlphaMode::AlphaToCoverage,
            CookedAlpha::Add => AlphaMode::Add,
            CookedAlpha::Multiply => AlphaMode::Multiply,
        },
        depth_bias: cooked.depth_bias,
        uv_transform: Affine2::from_cols_array(&uv),
        ..default()
    }
}

fn material_of(
    cooked: &CookedMaterial,
    images: &[Handle<Image>],
    stores: &mut PeopleStores,
) -> AnyMaterial {
    let base = standard_of(&cooked.base, images);
    match cooked.kind {
        MaterialKind::Standard => AnyMaterial::Standard(stores.standard.add(base)),
        MaterialKind::Skin { params } => AnyMaterial::Skin(stores.skin.add(ExtendedMaterial {
            base,
            extension: SkinExtension {
                params: Vec4::from_array(params),
            },
        })),
        MaterialKind::Hair { params, tint } => {
            AnyMaterial::Hair(stores.hair.add(ExtendedMaterial {
                base,
                extension: HairExtension {
                    params: Vec4::from_array(params),
                    tint: Vec4::from_array(tint),
                },
            }))
        }
        MaterialKind::Eye { params } => AnyMaterial::Eye(stores.eye.add(ExtendedMaterial {
            base,
            extension: EyeExtension {
                params: Vec4::from_array(params),
            },
        })),
        MaterialKind::Cloth { params } => AnyMaterial::Cloth(stores.cloth.add(ExtendedMaterial {
            base,
            extension: ClothExtension {
                params: Vec4::from_array(params),
            },
        })),
    }
}
