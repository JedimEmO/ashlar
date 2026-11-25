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
mod texture;
mod workshop;

use std::collections::BTreeMap;

/// Rigs, poses and clips, for a game that plays them on a spawned person.
pub use ashlar_people_anim as anim;
pub use texture::{TextureRole, TextureWrap, filtered_sampler, texture_image};
pub use workshop::{PeopleDetail, PeopleStores, PeopleWorkshop};

use ashlar_people::{BakedMesh, MaterialBinding, SocketId};
use ashlar_people_skin::{HairTextureSet, MaterialSynthCatalog, RgbaImage, SkinTextureSet};
use ashlar_people_wardrobe::{
    ClothBoneCollider, ClothSimData, ClothSimState, EquippedCharacter, FittedAttachment,
    WorldCapsule, posed_cloth_capsules, rest_cloth_capsules, rest_pose_capsules,
};
use bevy::{
    asset::{RenderAssetUsages, embedded_asset},
    camera::visibility::NoFrustumCulling,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    light::NotShadowCaster,
    mesh::{
        Indices, PrimitiveTopology, VertexAttributeValues,
        morph::{MeshMorphWeights, MorphAttributes},
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{
        AsBindGroup, Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor,
        TextureViewDimension,
    },
    shader::ShaderRef,
};

/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our native
/// WESL soft-diffuse, two-lobe-specular skin shader.
pub type SkinMaterial = ExtendedMaterial<StandardMaterial, SkinExtension>;

/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our native
/// WESL anisotropic strand-highlight hair shader.
pub type HairMaterial = ExtendedMaterial<StandardMaterial, HairExtension>;

/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our native
/// WESL corneal refraction parallax & wet tear-film shader.
pub type EyeMaterial = ExtendedMaterial<StandardMaterial, EyeExtension>;

/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our native
/// WESL grazing Charlie / velvet-linen cloth sheen shader.
pub type ClothMaterial = ExtendedMaterial<StandardMaterial, ClothExtension>;

/// Custom Bevy 0.20 `MaterialExtension` for biological human skin shading.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SkinExtension {
    /// `(melanin, scatter, vellus_sheen, pore_relief)`, each in `0..=1`.
    #[uniform(100)]
    pub params: Vec4,
}

impl MaterialExtension for SkinExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/skin_sss.wesl".into()
    }
}

/// Custom Bevy 0.20 `MaterialExtension` for dual-lobe Kajiya-Kay hair shading.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct HairExtension {
    /// `(anisotropy, strand_jitter, root_darkening, back_light)`, each in `0..=1`.
    #[uniform(100)]
    pub params: Vec4,
    /// Linear hair pigment in `rgb`. `w` is 1 for soft hashed card edges, 0 for a hard cutoff.
    #[uniform(101)]
    pub tint: Vec4,
}

impl MaterialExtension for HairExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/hair_kajiya.wesl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/hair_prepass.wesl".into()
    }
}

/// Custom Bevy 0.20 `MaterialExtension` for corneal parallax refraction & wet eye sheen.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct EyeExtension {
    /// `(refraction_depth, iris_radius_uv, unused, unused)`.
    #[uniform(100)]
    pub params: Vec4,
}

impl MaterialExtension for EyeExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/eye_wet.wesl".into()
    }
}

/// Custom Bevy 0.20 `MaterialExtension` for woven/velvet cloth grazing sheen.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct ClothExtension {
    /// `(sheen_strength, unused, unused, unused)`.
    #[uniform(100)]
    pub params: Vec4,
}

impl MaterialExtension for ClothExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/cloth_sheen.wesl".into()
    }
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

/// Shared resource holding the procedural Studio Softbox HDR cubemap (`Rgba16Float`)
/// ready to attach to any camera via Bevy 0.20's `GeneratedEnvironmentMapLight`.
#[derive(Resource, Clone, Debug)]
pub struct StudioEnvironmentMap {
    /// Handle to the 6-face HDR cubemap image.
    pub cubemap: Handle<Image>,
}

/// Bevy 0.20 plugin registering ashlar's people WESL shaders, studio IBL, and animation systems.
#[derive(Default)]
pub struct AshlarPeoplePlugin;

impl Plugin for AshlarPeoplePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "skin_sss.wesl");
        embedded_asset!(app, "hair_kajiya.wesl");
        embedded_asset!(app, "hair_prepass.wesl");
        embedded_asset!(app, "eye_wet.wesl");
        embedded_asset!(app, "cloth_sheen.wesl");
        app.init_resource::<ClothWind>()
            .add_plugins((
                MaterialPlugin::<SkinMaterial>::default(),
                MaterialPlugin::<HairMaterial>::default(),
                MaterialPlugin::<EyeMaterial>::default(),
                MaterialPlugin::<ClothMaterial>::default(),
            ))
            .add_systems(PreStartup, init_shared_render_resources)
            .add_systems(
                Update,
                (
                    animate_procedural_characters,
                    thin_shadows,
                    step_simulated_cloth.after(animate_procedural_characters),
                ),
            );
    }
}

fn init_shared_render_resources(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let studio_cube = generate_studio_hdr_cubemap(256);
    let cubemap = images.add(studio_cube);
    commands.insert_resource(StudioEnvironmentMap { cubemap });
}

/// Direction from the subject to the key softbox in [`generate_studio_hdr_cubemap`].
pub const STUDIO_KEY_DIRECTION: Vec3 = Vec3::new(0.55, 0.52, 0.66);
/// Share of the light outside that reaches the teeth and tongue.
const MOUTH_INTERIOR_LIGHT: f32 = 0.3;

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

/// Curated full-face `ARKit` expression presets for testing facial morph targets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExpressionPreset {
    /// Relaxed neutral face with natural periodic blinking.
    #[default]
    NaturalBlink,
    /// Broad smile (`mouthSmileLeft/Right` + `cheekSquintLeft/Right`).
    BigSmile,
    /// Surprised open mouth (`jawOpen` + `browInnerUp` + `eyeWideLeft/Right`).
    JawOpenSurprise,
    /// Angry scowl (`browDownLeft/Right` + `noseSneerLeft/Right` + `mouthFrownLeft/Right`).
    AngryFrown,
    /// Puffed cheeks & puckered lips (`cheekPuff` + `mouthPucker`).
    CheekPuff,
    /// Playful wink & smirk (`eyeBlinkLeft` + `mouthSmileLeft`).
    WinkSmirk,
    /// Both eyes closed (`eyeBlinkLeft` + `eyeBlinkRight`).
    EyesClosed,
}

impl ExpressionPreset {
    /// Cycle to the next expression preset.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::NaturalBlink => Self::BigSmile,
            Self::BigSmile => Self::JawOpenSurprise,
            Self::JawOpenSurprise => Self::AngryFrown,
            Self::AngryFrown => Self::CheekPuff,
            Self::CheekPuff => Self::WinkSmirk,
            Self::WinkSmirk => Self::EyesClosed,
            Self::EyesClosed => Self::NaturalBlink,
        }
    }

    /// Human-readable preset label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::NaturalBlink => "Natural Blink",
            Self::BigSmile => "Big Smile",
            Self::JawOpenSurprise => "Jaw Open / Surprise",
            Self::AngryFrown => "Angry Frown",
            Self::CheekPuff => "Cheek Puff",
            Self::WinkSmirk => "Wink & Smirk",
            Self::EyesClosed => "Eyes Closed",
        }
    }
}

/// Root marker component placed on a spawned ashlar's people character entity.
#[derive(Component, Debug)]
pub struct AshlarPerson {
    /// Mapping from canonical bone name → Bevy joint [`Entity`].
    pub bone_entities: BTreeMap<String, Entity>,
    /// Mapping from canonical [`SocketId`] → Bevy socket anchor [`Entity`].
    pub socket_entities: BTreeMap<SocketId, Entity>,
    /// Primary skinned body [`Entity`] (carries [`MeshMorphWeights`] directly).
    pub body_entity: Entity,
    /// Optional 3D eyelash [`Entity`] whose `eyeBlinkLeft/Right` morphs sync with the body.
    pub eyelash_entity: Option<Entity>,
    /// Ordered runtime morph target names (e.g. `ARKit` expression names).
    pub morph_names: Vec<String>,
}

/// Procedural idle/breathing/blinking/walk animation component.
#[derive(Component, Debug)]
pub struct PersonAnimation {
    /// Whether animation playback is active.
    pub playing: bool,
    /// Name of the clip to play from the person's [`PersonClips`]. `None`, or a name the
    /// person has no clip for, stands at rest with breath and blinks.
    pub clip: Option<String>,
    /// Accumulated animation phase in seconds.
    pub time: f32,
    /// The clip being left, while the person changes from one to another.
    pub leaving: Option<Leaving>,
    /// Active full-face `ARKit` expression preset.
    pub expression: ExpressionPreset,
}

/// A clip a person is changing out of.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaving {
    /// Its name in the person's [`PersonClips`].
    pub clip: String,
    /// The time into it, in seconds. It is the caller's to move on.
    pub time: f32,
    /// How far the change has gone: 0 is all the old clip, 1 all the new.
    pub progress: f32,
}

impl Default for PersonAnimation {
    fn default() -> Self {
        Self {
            playing: true,
            clip: None,
            time: 0.0,
            leaving: None,
            expression: ExpressionPreset::NaturalBlink,
        }
    }
}

/// Rest local transform stored on every spawned bone so procedural animation
/// layers cleanly over any auto-fitted character proportions.
#[derive(Component, Clone, Copy, Debug)]
pub struct BoneRestPose {
    /// Canonical bone name.
    pub name: &'static str,
    /// Rest translation relative to parent bone.
    pub translation: Vec3,
    /// Rest rotation relative to parent bone.
    pub rotation: Quat,
    /// Index of the bone in the person's skeleton, which is its index in a pose.
    pub index: usize,
    /// The bone's rotation when the person stands at rest.
    pub relaxed: Quat,
    /// How far the bone is moved when the person stands at rest. Zero but for the pelvis.
    pub relaxed_offset: Vec3,
}

/// The measured skeleton of a spawned person, on the person's root entity.
///
/// A game retargets motion against it with [`anim::retarget`] and puts the clips in a
/// [`PersonClips`] beside it.
#[derive(Component, Clone, Debug)]
pub struct PersonRig(pub anim::Rig);

/// The clips a spawned person can play, on the person's root entity.
#[derive(Component, Clone, Debug, Default)]
pub struct PersonClips(pub anim::ClipSet);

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

/// On a person's root: only the body, the hair's volume and the garments cast shadows.
///
/// Lashes, brows, eyes, teeth, hair cards, buttons, buckles and laces are then left out
/// of every shadow pass. At a few metres their shadows cannot be told from none, and
/// they are most of a person's draws and, with the hair cards, a third of the triangles.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ThinShadows;

/// The parts of a person whose shadows [`ThinShadows`] drops, by a word in their name.
const SHADOWLESS: [&str; 13] = [
    "eyes",
    "eyelashes",
    "tear",
    "eyebrows",
    "teeth",
    "tongue",
    "cards",
    "fasteners",
    "buckle",
    "laces",
    "binding",
    "stud",
    "band",
];

fn thin_shadows(
    mut commands: Commands,
    people: Query<Entity, Added<ThinShadows>>,
    children: Query<&Children>,
    parts: Query<&Name, With<Mesh3d>>,
) {
    for person in &people {
        for part in children.iter_descendants(person) {
            let Ok(name) = parts.get(part) else {
                continue;
            };
            if SHADOWLESS.iter().any(|word| name.as_str().contains(word)) {
                commands.entity(part).insert(NotShadowCaster);
            }
        }
    }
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
            name: leak_known_bone_name(&bone.name),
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
    for aux in &equipped.character.aux_meshes {
        if aux.positions.is_empty() || aux.indices.is_empty() {
            continue;
        }
        let mesh_h = stores.meshes.add(baked_mesh_to_bevy(aux));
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
    });

    SpawnedCharacter {
        root,
        joints: joint_entities,
        morph_entity: Some(body_ent),
    }
}

fn leak_known_bone_name(name: &str) -> &'static str {
    match name {
        "Root" => "Root",
        "hips" | "pelvis" => "pelvis",
        "spine_01" => "spine_01",
        "spine_02" => "spine_02",
        "spine_03" | "chest" => "spine_03",
        "neck" | "neck_01" => "neck_01",
        "head" => "head",
        "jaw" => "jaw",
        "clavicle_l" => "clavicle_l",
        "upperarm_l" => "upperarm_l",
        "forearm_l" | "lowerarm_l" => "lowerarm_l",
        "hand_l" => "hand_l",
        "clavicle_r" => "clavicle_r",
        "upperarm_r" => "upperarm_r",
        "forearm_r" | "lowerarm_r" => "lowerarm_r",
        "hand_r" => "hand_r",
        "thigh_l" => "thigh_l",
        "shin_l" | "calf_l" => "calf_l",
        "foot_l" => "foot_l",
        "thigh_r" => "thigh_r",
        "shin_r" | "calf_r" => "calf_r",
        "foot_r" => "foot_r",
        _ => "other",
    }
}

fn animate_procedural_characters(
    time: Res<Time>,
    mut chars: Query<(
        &AshlarPerson,
        &mut PersonAnimation,
        Option<&PersonClips>,
        Option<&InheritedVisibility>,
    )>,
    mut bones: Query<(&BoneRestPose, &mut Transform)>,
    mut mesh_morphs: Query<&mut MeshMorphWeights>,
) {
    let dt = time.delta_secs();
    for (ch, mut anim, clips, shown) in &mut chars {
        if anim.playing {
            anim.time += dt;
        }
        // A person nobody can see keeps the pose they had: moving fifty bones marks
        // fifty transforms and every skin under them as changed.
        if shown.is_some_and(|shown| !shown.get()) {
            continue;
        }
        let t = anim.time;
        let breathe = (t * 1.35).sin();
        // A clip, when the person has the one asked for, is the whole pose.
        let pose = anim
            .clip
            .as_deref()
            .and_then(|name| clips.and_then(|clips| clips.0.get(name)))
            .map(|clip| clip.sample(t))
            .map(|pose| {
                let old = anim.leaving.as_ref().and_then(|leaving| {
                    let clip = clips?.0.get(&leaving.clip)?;
                    Some((clip.sample(leaving.time), leaving.progress.clamp(0.0, 1.0)))
                });
                match old {
                    // Eased, so the change neither starts nor ends with a jerk.
                    Some((old, x)) => old.blend(&pose, x * x * (3.0 - 2.0 * x)),
                    None => pose,
                }
            });

        for &bone_ent in ch.bone_entities.values() {
            let Ok((rest, mut tf)) = bones.get_mut(bone_ent) else {
                continue;
            };
            let (rot, offset) = if let Some(pose) = &pose {
                (
                    pose.rotations
                        .get(rest.index)
                        .copied()
                        .unwrap_or(Quat::IDENTITY),
                    if rest.name == "pelvis" {
                        pose.pelvis_offset
                    } else {
                        Vec3::ZERO
                    },
                )
            } else {
                // Standing at rest, with breath and a head that drifts.
                let over = match rest.name {
                    "spine_01" => Quat::from_rotation_x(0.014 * breathe),
                    "spine_03" => Quat::from_rotation_x(0.018 * breathe),
                    "neck_01" => Quat::from_rotation_y(0.05 * (t * 0.55).sin()),
                    "head" => {
                        let micro_saccade = ((t * 2.7).sin() * (t * 1.13).cos()).powi(3) * 0.025;
                        Quat::from_rotation_y(0.09 * (t * 0.55).sin() + micro_saccade)
                            * Quat::from_rotation_x(0.025 * (t * 0.85).cos())
                    }
                    _ => Quat::IDENTITY,
                };
                (rest.relaxed * over, rest.relaxed_offset)
            };
            tf.translation = rest.translation + offset;
            tf.rotation = rest.rotation * rot;
        }

        // Natural periodic blink every ~3.4s + expressive full-face ARKit preset.
        let blink_phase = t % 3.4;
        let blink_w = if blink_phase < 0.16 {
            ((blink_phase / 0.16) * std::f32::consts::PI).sin()
        } else {
            0.0
        };
        let pulse = 0.55 + 0.45 * (t * 2.2).sin();

        let blink_l = eval_preset_weight(anim.expression, "eyeBlinkLeft", pulse, blink_w);
        let blink_r = eval_preset_weight(anim.expression, "eyeBlinkRight", pulse, blink_w);

        if let Ok(mut mmw) = mesh_morphs.get_mut(ch.body_entity)
            && let MeshMorphWeights::Value { weights } = mmw.as_mut()
        {
            for (i, w) in weights.iter_mut().enumerate() {
                let name = ch.morph_names.get(i).map_or("", String::as_str);
                *w = eval_preset_weight(anim.expression, name, pulse, blink_w);
            }
        }

        // Keep 3D eyelashes synchronized in lockstep with upper-eyelid blinks!
        if let Some(lash_ent) = ch.eyelash_entity
            && let Ok(mut mmw) = mesh_morphs.get_mut(lash_ent)
            && let MeshMorphWeights::Value { weights } = mmw.as_mut()
            && weights.len() >= 2
        {
            weights[0] = blink_l;
            weights[1] = blink_r;
        }
    }
}

fn eval_preset_weight(preset: ExpressionPreset, target: &str, pulse: f32, blink_w: f32) -> f32 {
    match preset {
        ExpressionPreset::NaturalBlink => match target {
            "eyeBlinkLeft" | "eyeBlinkRight" => blink_w,
            _ => 0.0,
        },
        ExpressionPreset::BigSmile => match target {
            "mouthSmileLeft" | "mouthSmileRight" => pulse,
            "cheekSquintLeft" | "cheekSquintRight" => 0.65 * pulse,
            "jawOpen" => 0.18 * pulse,
            _ => 0.0,
        },
        ExpressionPreset::JawOpenSurprise => match target {
            "jawOpen" => 0.95 * pulse,
            "browInnerUp" => 0.90 * pulse,
            "eyeWideLeft" | "eyeWideRight" => 0.85 * pulse,
            _ => 0.0,
        },
        ExpressionPreset::AngryFrown => match target {
            "browDownLeft" | "browDownRight" => pulse,
            "noseSneerLeft" | "noseSneerRight" => 0.75 * pulse,
            "mouthFrownLeft" | "mouthFrownRight" => 0.85 * pulse,
            "eyeSquintLeft" | "eyeSquintRight" => 0.55 * pulse,
            _ => 0.0,
        },
        ExpressionPreset::CheekPuff => match target {
            "cheekPuff" => pulse,
            "mouthPucker" => 0.80 * pulse,
            _ => 0.0,
        },
        ExpressionPreset::WinkSmirk => match target {
            "eyeBlinkLeft" => pulse,
            "mouthSmileLeft" => 0.85 * pulse,
            "cheekSquintLeft" => 0.55 * pulse,
            _ => 0.0,
        },
        ExpressionPreset::EyesClosed => match target {
            "eyeBlinkLeft" | "eyeBlinkRight" => 1.0,
            _ => 0.0,
        },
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
