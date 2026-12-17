//! Loading cooked people: a recipe, the body and the head it names and the garments.
//!
//! A content step writes a person as a `.person` recipe naming a `.body`, a `.head` and
//! the `.garment` files they wear, all in one directory. Each loads as an asset of its
//! own. A body's, a head's or a garment's meshes, maps and materials are labelled assets
//! of its file, so everybody who loads the same file holds the same handles, and the GPU
//! holds them once.
//!
//! What is done with them, the spawn and the dressing, is in [`crate::dress`].

use ashlar_people::{
    BodyRegionMask, HairClipMode,
    cooked::{
        BODY_EXTENSION, CookedAlpha, CookedBody, CookedBone, CookedClip, CookedDistant,
        CookedDrawn, CookedError, CookedGarment, CookedHead, CookedImage, CookedMaterial,
        CookedMesh, CookedPart, CookedSocket, CookedStandard, GARMENT_EXTENSION, HEAD_EXTENSION,
        MAP_EXTENSION, MapEncoding, MaterialKind, PERSON_EXTENSION, PersonRecipe, Shown,
    },
};
use std::{collections::BTreeMap, sync::Arc};

use ashlar_people_anim::{self as anim, Clip, MotionBank, Pose};
use bevy::{
    asset::{AssetLoader, LoadContext, ParseAssetPathError, RenderAssetUsages, io::Reader},
    ecs::system::SystemParam,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    math::Affine2,
    mesh::{
        Indices, PrimitiveTopology, VertexAttributeValues, morph::MorphAttributes,
        skinning::SkinnedMeshInverseBindposes,
    },
    pbr::ExtendedMaterial,
    prelude::*,
    render::render_resource::{Extent3d, Face, TextureDimension, TextureFormat},
};

use ashlar_bevy::CustomMaterial;

use crate::{
    ClothExtension, ClothMaterial, EyeExtension, EyeMaterial, HairExtension, HairMaterial,
    SkinExtension, SkinMaterial,
    materials::{Asked, Of, PersonMaps, PersonMaterialRequest, PersonMaterials, SkinVariant},
};

/// A person's recipe as a Bevy asset: their body, their head, and the garments they wear.
///
/// All are loaded with it, from beside its file. A game that dresses somebody otherwise
/// puts another recipe's `garments` in their [`crate::Outfit`].
#[derive(Asset, TypePath, Debug, Clone)]
pub struct PersonAsset {
    /// The body.
    #[dependency]
    pub body: Handle<BodyAsset>,
    /// The head, cut for that body; `None` for a character cooked whole.
    #[dependency]
    pub head: Option<Handle<HeadAsset>>,
    /// The garments, in the order they are put on.
    #[dependency]
    pub garments: Vec<Handle<GarmentAsset>>,
}

/// A cooked body as a Bevy asset, its meshes, maps and materials loaded as labelled assets.
#[derive(Asset, TypePath, Debug)]
pub struct BodyAsset {
    pub(crate) bones: Vec<CookedBone>,
    pub(crate) sockets: Vec<CookedSocket>,
    pub(crate) parts: Vec<Drawable>,
    pub(crate) inverse_bindposes: Handle<SkinnedMeshInverseBindposes>,
    pub(crate) clips: Arc<MotionBank>,
    pub(crate) fit: u64,
    /// The skin below the neck past street detail, a piece a region.
    pub(crate) distant: Vec<CookedDistant>,
    /// The base colour of the body's own skin, linear, which its pieces past street
    /// detail are coloured in.
    pub(crate) skin_base: Vec3,
    /// The skeleton measured, and which feet each clip has down, for holding them there.
    /// `None` for a skeleton with no pelvis, arms or legs to measure.
    pub(crate) feet: Option<Arc<BodyFeet>>,
    /// How far its eye-look shapes turn its eyes, for a body whose eyes have no bones.
    pub(crate) eye_shapes: Option<crate::EyeShapes>,
    /// Whether its eyes are turned by the shapes of its head: its skeleton is measured,
    /// its eyes have no bones and no shape of its own turns them.
    pub(crate) eyes_of_head: bool,
    /// What of the body hangs loose and swings, `None` for a body nothing of which does.
    pub(crate) sways: Option<crate::Sways>,
}

/// A body's skeleton measured for its feet, and which feet each of its clips has down.
#[derive(Debug)]
pub struct BodyFeet {
    /// The skeleton, measured.
    pub rig: anim::Rig,
    /// Each clip's feet, by the clip's name.
    pub contacts: Arc<BTreeMap<String, anim::Contacts>>,
}

impl BodyFeet {
    /// Measures `bones` and works out the feet of each clip in `bank`.
    #[must_use]
    pub fn of(bones: &[CookedBone], bank: &MotionBank) -> Option<Self> {
        let rig = anim::Rig::from_cooked(bones)?;
        let contacts = bank
            .clips()
            .iter()
            .map(|clip| (clip.name.clone(), anim::Contacts::of_compressed(&rig, clip)))
            .collect();
        Some(Self {
            rig,
            contacts: Arc::new(contacts),
        })
    }
}

impl BodyAsset {
    /// The compressed motion bank the body plays.
    #[must_use]
    pub fn clips(&self) -> &MotionBank {
        &self.clips
    }

    /// What a garment cut for this body carries: see [`CookedBody::fit`].
    #[must_use]
    pub const fn fit(&self) -> u64 {
        self.fit
    }

    /// How many bones the skeleton has.
    #[must_use]
    pub const fn bones(&self) -> usize {
        self.bones.len()
    }
}

/// A cooked head as a Bevy asset, its meshes, maps and materials loaded as labelled
/// assets.
///
/// Its skin has no maps of its own: it is drawn with the body's, in the person's colouring,
/// and so is the rest of their skin.
#[derive(Asset, TypePath, Debug)]
pub struct HeadAsset {
    fits: u64,
    pub(crate) morph_names: Vec<String>,
    /// The face's parts and the hair, each with its own material.
    pub(crate) parts: Vec<Drawable>,
    /// The skin of the head and the neck, with no material, and its triangles.
    pub(crate) skin: Vec<(CookedPart, Handle<Mesh>, u32)>,
    /// The person's colouring, which their skin is drawn in.
    pub(crate) tone: Option<SkinTone>,
    /// The colour map of the head's own skin, in the person's colouring, for a head cooked
    /// for close-ups. Its skin is drawn in it over the body's other maps.
    pub(crate) skin_map: Option<Handle<Image>>,
    /// The head past street detail.
    pub(crate) distant: Vec<CookedDistant>,
    /// How far its eye-look shapes turn its eyes, for a head that has the eyes of a body
    /// whose eyes have no bones.
    pub(crate) eye_shapes: Option<crate::EyeShapes>,
}

impl HeadAsset {
    /// The [`BodyAsset::fit`] of the body it was cut for.
    #[must_use]
    pub const fn fits(&self) -> u64 {
        self.fits
    }
}

/// What a person's skin is drawn in over the body's maps: the base colour the maps are
/// multiplied by, and the skin shader's values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SkinTone {
    pub(crate) base_color: LinearRgba,
    pub(crate) params: Vec4,
}

/// A cooked garment as a Bevy asset, its meshes, maps and materials loaded as labelled
/// assets.
#[derive(Asset, TypePath, Debug)]
pub struct GarmentAsset {
    slot: String,
    fits: u64,
    covers: BodyRegionMask,
    hair: HairClipMode,
    pub(crate) parts: Vec<Drawable>,
    /// The garment past street detail.
    pub(crate) distant: Vec<CookedDistant>,
    /// What of it hangs loose and swings, as cooked: its bones are the body's it fits.
    pub(crate) sways: Vec<ashlar_people::cooked::CookedSway>,
}

impl GarmentAsset {
    /// The slot it was cut for, such as `cloak`.
    #[must_use]
    pub fn slot(&self) -> &str {
        &self.slot
    }

    /// The [`BodyAsset::fit`] of the body it was cut for.
    #[must_use]
    pub const fn fits(&self) -> u64 {
        self.fits
    }

    /// The regions of the body's skin it hides.
    #[must_use]
    pub const fn covers(&self) -> BodyRegionMask {
        self.covers
    }

    /// How it clips the hair under it.
    #[must_use]
    pub const fn hair(&self) -> HairClipMode {
        self.hair
    }
}

/// One part, with the handles it is drawn with.
#[derive(Debug, Clone)]
pub(crate) struct Drawable {
    pub(crate) part: CookedPart,
    pub(crate) mesh: Handle<Mesh>,
    pub(crate) material: AnyMaterial,
    /// The mesh's triangles, which are not to be read from the mesh once it is on the
    /// GPU.
    pub(crate) triangles: u32,
    /// The names of the mesh's shapes, in order. Empty for a part with none.
    pub(crate) shapes: Vec<String>,
}

/// A handle to one of the people's materials, whichever shader it is, or to a game's own.
#[derive(Debug, Clone)]
pub(crate) enum AnyMaterial {
    Standard(Handle<StandardMaterial>),
    Skin(Handle<SkinMaterial>),
    Hair(Handle<HairMaterial>),
    Eye(Handle<EyeMaterial>),
    Cloth(Handle<ClothMaterial>),
    /// A game's own, and what its provider was asked for it; no request for the one the
    /// distant levels are drawn in.
    Custom {
        material: CustomMaterial,
        asked: Option<Arc<Asked>>,
    },
}

impl AnyMaterial {
    /// The material's asset.
    pub(crate) fn id(&self) -> bevy::asset::UntypedAssetId {
        match self {
            Self::Standard(handle) => handle.id().untyped(),
            Self::Skin(handle) => handle.id().untyped(),
            Self::Hair(handle) => handle.id().untyped(),
            Self::Eye(handle) => handle.id().untyped(),
            Self::Cloth(handle) => handle.id().untyped(),
            Self::Custom { material, .. } => material.id(),
        }
    }

    /// Puts the material on `entity`.
    pub(crate) fn insert(&self, entity: &mut EntityCommands<'_>) {
        match self {
            Self::Standard(handle) => {
                entity.insert(MeshMaterial3d(handle.clone()));
            }
            Self::Skin(handle) => {
                entity.insert(MeshMaterial3d(handle.clone()));
            }
            Self::Hair(handle) => {
                entity.insert(MeshMaterial3d(handle.clone()));
            }
            Self::Eye(handle) => {
                entity.insert(MeshMaterial3d(handle.clone()));
            }
            Self::Cloth(handle) => {
                entity.insert(MeshMaterial3d(handle.clone()));
            }
            Self::Custom { material, .. } => material.insert(entity),
        }
    }
}

/// Why a cooked person's file did not load.
#[derive(Debug, thiserror::Error)]
pub enum PersonLoadError {
    /// The file could not be read.
    #[error("the file did not read: {0}")]
    Io(#[from] std::io::Error),
    /// The file is not a cooked file this reader takes.
    #[error(transparent)]
    Cooked(#[from] CookedError),
    /// A recipe names a file by a path the asset server does not take.
    #[error("the recipe names a file by a path the asset server does not take: {0}")]
    Path(#[from] ParseAssetPathError),
}

/// Reads `.person` recipes, and asks for the body and the garments each names.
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
        context: &mut LoadContext<'_>,
    ) -> Result<PersonAsset, PersonLoadError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let recipe = PersonRecipe::from_bytes(&bytes)?;
        let body = context.path().resolve_embed_str(&recipe.body)?;
        let head = recipe
            .head
            .as_deref()
            .map(|head| context.path().resolve_embed_str(head))
            .transpose()?;
        let mut garments = Vec::with_capacity(recipe.garments.len());
        for garment in &recipe.garments {
            let path = context.path().resolve_embed_str(garment)?;
            garments.push(context.load(path));
        }
        Ok(PersonAsset {
            body: context.load(body),
            head: head.map(|head| context.load(head)),
            garments,
        })
    }

    fn extensions(&self) -> &[&str] {
        &[PERSON_EXTENSION]
    }
}

/// Reads `.body` files.
#[derive(Default, TypePath)]
pub struct BodyLoader {
    /// The game's provider, asked for each of the file's materials.
    pub(crate) materials: Option<Arc<dyn PersonMaterials>>,
}

impl AssetLoader for BodyLoader {
    type Asset = BodyAsset;
    type Settings = ();
    type Error = PersonLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        context: &mut LoadContext<'_>,
    ) -> Result<BodyAsset, PersonLoadError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let body = CookedBody::from_bytes(&bytes)?;
        let fit = body.fit();
        let inverse_bindposes = context.add_labeled_asset(
            "inverse_bindposes",
            SkinnedMeshInverseBindposes::from(
                body.inverse_bindposes
                    .iter()
                    .map(Mat4::from_cols_array)
                    .collect::<Vec<_>>(),
            ),
        );
        let clips = Arc::new(MotionBank::from_cooked_clips(&body.clips));
        let skin_base = body
            .drawn
            .parts
            .iter()
            .find(|part| matches!(part.shown, Shown::Uncovered(_)))
            .and_then(|part| body.drawn.materials.get(part.material as usize))
            .map_or(Vec3::ONE, |material| {
                let [r, g, b, _] = material.base.base_color;
                Vec3::new(r, g, b)
            });
        let feet = BodyFeet::of(&body.bones, &clips).map(Arc::new);
        let boned = |feet: &Arc<BodyFeet>| {
            anim::Side::BOTH
                .iter()
                .any(|side| feet.rig.eye(*side).is_some())
        };
        let eye_shapes = feet
            .as_ref()
            .filter(|feet| !boned(feet))
            .and_then(|_| crate::EyeShapes::of(&body.drawn.meshes));
        Ok(BodyAsset {
            eyes_of_head: eye_shapes.is_none() && feet.as_ref().is_some_and(|feet| !boned(feet)),
            feet,
            eye_shapes,
            sways: crate::Sways::of(&body.drawn.sways, &body.bones),
            parts: drawables(body.drawn, context, self.materials.as_ref(), &Of::Body),
            bones: body.bones,
            sockets: body.sockets,
            inverse_bindposes,
            clips,
            fit,
            distant: body.distant,
            skin_base,
        })
    }

    fn extensions(&self) -> &[&str] {
        &[BODY_EXTENSION]
    }
}

/// Reads `.head` files.
#[derive(Default, TypePath)]
pub struct HeadLoader {
    /// The game's provider, asked for each of the file's materials.
    pub(crate) materials: Option<Arc<dyn PersonMaterials>>,
}

impl AssetLoader for HeadLoader {
    type Asset = HeadAsset;
    type Settings = ();
    type Error = PersonLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        context: &mut LoadContext<'_>,
    ) -> Result<HeadAsset, PersonLoadError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let head = CookedHead::from_bytes(&bytes)?;
        let is_skin = |part: &CookedPart| matches!(part.shown, Shown::Uncovered(_));
        let eye_shapes = crate::EyeShapes::of(&head.drawn.meshes);
        let skin = head.drawn.only(is_skin);
        let tone = skin.parts.first().and_then(|part| {
            let material = skin.materials.get(part.material as usize)?;
            let MaterialKind::Skin { params } = material.kind else {
                return None;
            };
            let [r, g, b, a] = material.base.base_color;
            Some(SkinTone {
                base_color: LinearRgba::new(r, g, b, a),
                params: Vec4::from_array(params),
            })
        });
        let skin_map = if let Some(part) = skin.parts.first()
            && let Some(material) = skin.materials.get(part.material as usize)
            && let Some(tex_idx) = material.base.base_color_texture
            && let Some(image) = skin.images.get(tex_idx as usize)
        {
            Some(load_image(image, "skin-map", context))
        } else {
            None
        };
        let meshes: Vec<(Handle<Mesh>, u32)> = skin
            .meshes
            .iter()
            .enumerate()
            .map(|(index, mesh)| {
                (
                    context.add_labeled_asset(format!("skin{index}"), mesh_of(mesh)),
                    triangles(mesh),
                )
            })
            .collect();
        Ok(HeadAsset {
            fits: head.fits,
            morph_names: head.morph_names,
            parts: drawables(
                head.drawn.only(|part| !is_skin(part)),
                context,
                self.materials.as_ref(),
                &Of::Head,
            ),
            skin: skin
                .parts
                .into_iter()
                .map(|part| {
                    let (mesh, triangles) = meshes[part.mesh as usize].clone();
                    (part, mesh, triangles)
                })
                .collect(),
            tone,
            skin_map,
            distant: head.distant,
            eye_shapes,
        })
    }

    fn extensions(&self) -> &[&str] {
        &[HEAD_EXTENSION]
    }
}

/// Reads `.garment` files.
#[derive(Default, TypePath)]
pub struct GarmentLoader {
    /// The game's provider, asked for each of the file's materials.
    pub(crate) materials: Option<Arc<dyn PersonMaterials>>,
}

impl AssetLoader for GarmentLoader {
    type Asset = GarmentAsset;
    type Settings = ();
    type Error = PersonLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        context: &mut LoadContext<'_>,
    ) -> Result<GarmentAsset, PersonLoadError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let garment = CookedGarment::from_bytes(&bytes)?;
        let of = Of::Garment(garment.slot.clone());
        Ok(GarmentAsset {
            sways: garment.drawn.sways.clone(),
            parts: drawables(garment.drawn, context, self.materials.as_ref(), &of),
            slot: garment.slot,
            fits: garment.fits,
            covers: garment.covers,
            hair: garment.hair,
            distant: garment.distant,
        })
    }

    fn extensions(&self) -> &[&str] {
        &[GARMENT_EXTENSION]
    }
}

/// The image of a map of a file: its own, added to the load under `label`, or the one
/// in the map file beside it that it names, which everything that names it shares.
fn load_image(image: &CookedImage, label: &str, context: &mut LoadContext<'_>) -> Handle<Image> {
    let Some(name) = &image.shared else {
        return context.add_labeled_asset(label.to_owned(), image_of(image));
    };
    match context.path().resolve_embed_str(name) {
        Ok(path) => context.load(path),
        Err(error) => {
            warn!("{}: the map `{name}` is not drawn: {error}", context.path());
            Handle::default()
        }
    }
}

/// Reads `.map` files: a map that the bodies, heads and garments beside it share.
#[derive(Default, TypePath)]
pub struct MapLoader;

impl AssetLoader for MapLoader {
    type Asset = Image;
    type Settings = ();
    type Error = PersonLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        _context: &mut LoadContext<'_>,
    ) -> Result<Image, PersonLoadError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        Ok(image_of(&CookedImage::from_map_bytes(&bytes)?))
    }

    fn extensions(&self) -> &[&str] {
        &[MAP_EXTENSION]
    }
}

/// The parts of `drawn`, each with its mesh and material added to the load as labelled
/// assets (`image3`, `material1`, `mesh0`). Each material is the game's when `provider`
/// gives one for it.
fn drawables(
    drawn: CookedDrawn,
    context: &mut LoadContext<'_>,
    provider: Option<&Arc<dyn PersonMaterials>>,
    of: &Of,
) -> Vec<Drawable> {
    let mut images = Vec::with_capacity(drawn.images.len());
    for (index, image) in drawn.images.iter().enumerate() {
        images.push(load_image(image, &format!("image{index}"), context));
    }
    let materials: Vec<AnyMaterial> = drawn
        .materials
        .iter()
        .enumerate()
        .map(|(index, material)| {
            let label = format!("material{index}");
            provider
                .and_then(|provider| {
                    let asked = Asked {
                        provider: Arc::clone(provider),
                        cooked: material.clone(),
                        maps: PersonMaps::of(&material.base, &images),
                        of: of.clone(),
                        parts: drawn
                            .parts
                            .iter()
                            .filter(|part| part.material as usize == index)
                            .cloned()
                            .collect(),
                        variant: SkinVariant::Cooked,
                    };
                    let custom = provider.material(&mut PersonMaterialRequest::loading(
                        &asked,
                        context,
                        label.clone(),
                    ))?;
                    Some(AnyMaterial::Custom {
                        material: custom,
                        asked: Some(Arc::new(asked)),
                    })
                })
                .unwrap_or_else(|| material_of(material, &images, &label, context))
        })
        .collect();
    let meshes: Vec<(Handle<Mesh>, u32)> = drawn
        .meshes
        .iter()
        .enumerate()
        .map(|(index, mesh)| {
            (
                context.add_labeled_asset(format!("mesh{index}"), mesh_of(mesh)),
                triangles(mesh),
            )
        })
        .collect();
    drawn
        .parts
        .into_iter()
        .map(|part| {
            let (mesh, triangles) = meshes[part.mesh as usize].clone();
            let shapes = drawn.meshes[part.mesh as usize]
                .morphs
                .iter()
                .map(|morph| morph.name.clone())
                .collect();
            Drawable {
                mesh,
                material: materials[part.material as usize].clone(),
                triangles,
                shapes,
                part,
            }
        })
        .collect()
}

/// How many triangles a cooked mesh has.
fn triangles(mesh: &CookedMesh) -> u32 {
    u32::try_from(mesh.indices.len() / 3).unwrap_or(u32::MAX)
}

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
    Clip::new(clip.name.clone(), frames, clip.speed, clip.looped).map(|made| {
        made.with_travel(clip.travel.clone())
            .with_contacts(clip.contacts.clone())
    })
}

/// A cooked map as a Bevy image, with its levels and its sampler.
pub(crate) fn image_of(cooked: &CookedImage) -> Image {
    let format = match (cooked.encoding, cooked.srgb) {
        (MapEncoding::Rgba8, true) => TextureFormat::Rgba8UnormSrgb,
        (MapEncoding::Rgba8, false) => TextureFormat::Rgba8Unorm,
        (MapEncoding::Bc7, true) => TextureFormat::Bc7RgbaUnormSrgb,
        (MapEncoding::Bc7, false) => TextureFormat::Bc7RgbaUnorm,
        (MapEncoding::Bc5, _) => TextureFormat::Bc5RgUnorm,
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

/// A cooked mesh as a Bevy mesh, with its skinning and its shapes where it has them.
pub(crate) fn mesh_of(cooked: &CookedMesh) -> Mesh {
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
        // A seated actor can move a small part entirely outside its
        // bind-pose bounds. Keep the per-joint boxes after extraction.
        if let Err(error) = mesh.generate_skinned_mesh_bounds() {
            warn!("Could not calculate character bounds: {error}");
        }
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
    standard_with(cooked, &PersonMaps::of(cooked, images))
}

/// A cooked standard material as Bevy's, drawn with `maps` in place of the ones it names.
pub(crate) fn standard_with(cooked: &CookedStandard, maps: &PersonMaps) -> StandardMaterial {
    let uv = cooked.uv_transform;
    StandardMaterial {
        base_color: linear(cooked.base_color),
        base_color_texture: maps.base_color.clone(),
        emissive: LinearRgba::new(
            cooked.emissive[0],
            cooked.emissive[1],
            cooked.emissive[2],
            cooked.emissive[3],
        ),
        emissive_texture: maps.emissive.clone(),
        perceptual_roughness: cooked.perceptual_roughness,
        metallic: cooked.metallic,
        metallic_roughness_texture: maps.metallic_roughness.clone(),
        reflectance: cooked.reflectance,
        specular_tint: linear(cooked.specular_tint),
        diffuse_transmission: cooked.diffuse_transmission,
        specular_transmission: cooked.specular_transmission,
        thickness: cooked.thickness,
        ior: cooked.ior,
        attenuation_distance: cooked.attenuation_distance,
        attenuation_color: linear(cooked.attenuation_color),
        normal_map_texture: maps.normal.clone(),
        flip_normal_map_y: cooked.flip_normal_map_y,
        occlusion_texture: maps.occlusion.clone(),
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

/// A cooked material as Bevy's: the standard material, under the extension its kind names.
pub(crate) enum MaterialValue {
    Standard(StandardMaterial),
    Skin(SkinMaterial),
    Hair(HairMaterial),
    Eye(EyeMaterial),
    Cloth(ClothMaterial),
}

/// `cooked` as Bevy's material, with its maps looked up in `images`.
pub(crate) fn material_value(cooked: &CookedMaterial, images: &[Handle<Image>]) -> MaterialValue {
    let base = standard_of(&cooked.base, images);
    match cooked.kind {
        MaterialKind::Skin { params } => MaterialValue::Skin(ExtendedMaterial {
            base,
            extension: SkinExtension::new(Vec4::from_array(params)),
        }),
        MaterialKind::Hair { params, tint } => MaterialValue::Hair(ExtendedMaterial {
            base,
            // The shaders read soft edges from `tint.w`; it is set from the one rule a game
            // reads too, so the two cannot disagree.
            extension: HairExtension::new(
                Vec4::from_array(params),
                Vec4::new(
                    tint[0],
                    tint[1],
                    tint[2],
                    match (cooked.soft_hair_edges(), cooked.hair_made_elsewhere()) {
                        (true, true) => ashlar_people::cooked::HAIR_MADE_ELSEWHERE,
                        (true, false) => 1.0,
                        (false, _) => 0.0,
                    },
                ),
            ),
        }),
        MaterialKind::Eye { params } => MaterialValue::Eye(ExtendedMaterial {
            base,
            extension: EyeExtension::new(Vec4::from_array(params)),
        }),
        MaterialKind::Cloth { params } => MaterialValue::Cloth(ExtendedMaterial {
            base,
            extension: ClothExtension::new(Vec4::from_array(params)),
        }),
        // `Standard`, and a kind newer than this reader, which is drawn in the standard
        // material it extends.
        _ => MaterialValue::Standard(base),
    }
}

fn material_of(
    cooked: &CookedMaterial,
    images: &[Handle<Image>],
    label: &str,
    context: &mut LoadContext<'_>,
) -> AnyMaterial {
    let label = label.to_owned();
    match material_value(cooked, images) {
        MaterialValue::Standard(m) => AnyMaterial::Standard(context.add_labeled_asset(label, m)),
        MaterialValue::Skin(m) => AnyMaterial::Skin(context.add_labeled_asset(label, m)),
        MaterialValue::Hair(m) => AnyMaterial::Hair(context.add_labeled_asset(label, m)),
        MaterialValue::Eye(m) => AnyMaterial::Eye(context.add_labeled_asset(label, m)),
        MaterialValue::Cloth(m) => AnyMaterial::Cloth(context.add_labeled_asset(label, m)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skinned_trim_keeps_its_joint_bounds_after_upload() {
        let mut trim = CookedMesh {
            positions: vec![[-0.1, 1.7, 0.], [0.1, 1.7, 0.], [0., 1.72, 0.]],
            normals: vec![[0., 0., 1.]; 3],
            indices: vec![0, 1, 2],
            ..Default::default()
        };
        assert!(mesh_of(&trim).skinned_mesh_bounds().is_none());
        trim.joint_indices = vec![[4, 7, 0, 0]; 3];
        trim.joint_weights = vec![[0.95, 0.05, 0., 0.]; 3];
        let mut mesh = mesh_of(&trim);
        let _upload = mesh.take_gpu_data().expect("render mesh");
        let bounds = mesh.skinned_mesh_bounds().expect("posed bounds");
        assert_eq!(bounds.aabbs.len(), 2);
    }

    #[test]
    fn the_hair_shader_is_told_soft_edges_by_the_rule_a_game_reads() {
        let mut cooked = CookedMaterial {
            kind: MaterialKind::Hair {
                params: [0.5; 4],
                tint: [0.2, 0.1, 0.05, 1.0],
            },
            base: ashlar_people::cooked::CookedStandard {
                alpha: CookedAlpha::Mask(0.5),
                ..standard_default()
            },
        };
        let soft = |cooked: &CookedMaterial| match material_value(cooked, &[]) {
            MaterialValue::Hair(hair) => hair.extension.uniform.tint.w,
            _ => panic!("hair"),
        };
        assert!(cooked.soft_hair_edges());
        assert_eq!(soft(&cooked), 1.0);
        cooked.base.alpha = CookedAlpha::Blend;
        assert!(!cooked.soft_hair_edges());
        assert_eq!(soft(&cooked), 0.0, "a blended beard is never cut");
        let MaterialKind::Hair { tint, .. } = &mut cooked.kind else {
            panic!("hair");
        };
        tint[3] = ashlar_people::cooked::HAIR_MADE_ELSEWHERE;
        assert_eq!(soft(&cooked), 0.0, "nor is one made elsewhere");
        cooked.base.alpha = CookedAlpha::Mask(0.27);
        assert_eq!(soft(&cooked), 2.0, "cards made elsewhere are told apart");
    }

    fn standard_default() -> ashlar_people::cooked::CookedStandard {
        ashlar_people::cooked::CookedStandard {
            base_color: [1.0; 4],
            base_color_texture: None,
            emissive: [0.0; 4],
            emissive_texture: None,
            perceptual_roughness: 0.5,
            metallic: 0.0,
            metallic_roughness_texture: None,
            reflectance: 0.5,
            specular_tint: [1.0; 4],
            diffuse_transmission: 0.0,
            specular_transmission: 0.0,
            thickness: 0.0,
            ior: 1.5,
            attenuation_distance: f32::INFINITY,
            attenuation_color: [1.0; 4],
            normal_map_texture: None,
            flip_normal_map_y: false,
            occlusion_texture: None,
            clearcoat: 0.0,
            clearcoat_perceptual_roughness: 0.5,
            anisotropy_strength: 0.0,
            anisotropy_rotation: 0.0,
            double_sided: false,
            cull: 2,
            unlit: false,
            fog_enabled: true,
            alpha: CookedAlpha::Opaque,
            depth_bias: 0.0,
            uv_transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        }
    }
}
