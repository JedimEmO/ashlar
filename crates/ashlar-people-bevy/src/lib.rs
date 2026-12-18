//! The Bevy adapter for ashlar's people: what a game links to draw, dress and animate them.
//!
//! A person reaches a game as cooked files: a `.person` recipe naming a `.body`, a
//! `.head` and the `.garment` files they wear. Put a [`PersonFile`] on an entity and
//! [`AshlarPeoplePlugin`] spawns the person under it when the files have loaded: a
//! skeleton, skinned parts, and materials over Bevy's standard one. What they wear is
//! their [`Outfit`], which a game can change at any time; the [`dress`] module has how.
//! People on one body share its meshes, maps and materials, each with a head of their
//! own, and a garment worn by several is held once.
//!
//! - [`SkinMaterial`] (`skin_sss.wesl`): diffuse lit once from the detailed normal and once
//!   from a smoothed one and mixed per channel, so red light softens the most and blue keeps
//!   the detail; a two-lobe specular; close-up pores on the specular; vellus sheen at grazing
//!   angles.
//! - [`HairMaterial`] (`hair_kajiya.wesl` + `hair_prepass.wesl`): anisotropic strand highlight,
//!   darker roots, light through the outer strands, and hashed cut-out cards, cut the same
//!   way in the prepass.
//! - [`EyeMaterial`] (`eye_wet.wesl`): corneal refraction parallax under a wet clearcoat, the
//!   lids' shade on the eyeball, and a softbox catchlight for the key light.
//! - [`ClothMaterial`] (`cloth_sheen.wesl`): grazing fibre sheen for garments.
//! - People take the share of `ashlar-bevy`'s [`AshlarInteriorLight`] room bounce that
//!   [`PeopleInteriorLightShare`] gives them.
//!
//! Every material is lit by Bevy's own PBR lighting, so a person answers to any light,
//! shadow, environment map and exposure the scene uses. A game that draws people in a
//! look of its own gives them its own Bevy materials through [`AshlarPersonMaterials`];
//! the [`materials`] module has how.
//!
//! [`PersonAnimation`] names the clip a person is in and the time into it. A body's clips
//! are compressed into a [`MotionBank`](anim::MotionBank) that everybody on the body
//! shares. At street detail the feet a clip has down are held where they were put down,
//! on level ground or on the game's through a [`PeopleGroundPlugin`], and the eyes and
//! the head turn to a look. The crate that makes people, `ashlar-people-bake`, is not a
//! dependency of this one.
//!
//! What a person does is somebody else's to decide. A driver writes a [`PersonDrive`]
//! on the person's root each frame, and [`DrivePlugin`] puts them there and in that
//! clip; [`Claims`] says which driver has them, and a [`PersonReach`] puts a hand
//! somewhere. The [`drive`] module has the whole of it.
//!
//! Each spawned person carries a [`PersonBuild`], their measures read from their
//! skeleton: where their eyes are for a look, how tall they are for the levels, how far a
//! foot finds ground, how wide they are for a crowd. A dwarf and an ogre on bodies of
//! their own are measured as theirs are.
//!
//! A person costs what their size on screen deserves. Past street detail they are one
//! mesh merged from the pieces their outfit shows, posed less often, and out of the
//! camera's view they are not posed; the [`levels`] module has how. A world can hold many
//! more people than are spawned: a [`PersonNear`] is spawned only while near the camera,
//! and holds nothing while away; the [`presence`] module has how.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
mod cooked;
mod distant;
pub mod dress;
pub mod drive;
mod gaze;
mod indoor;
pub mod levels;
pub mod materials;
mod person_build;
pub mod presence;
#[cfg(feature = "preview")]
pub mod preview;
mod shapes;
mod skins;
mod sway;

use std::collections::BTreeMap;
use std::sync::Arc;

/// The rooms' bounce light from `ashlar-bevy`; people take [`PeopleInteriorLightShare`] of it.
pub use ashlar_bevy::prelude::AshlarInteriorLight;
/// A game's own material, as a [`PersonMaterials`] provider returns it, and the marker on
/// every entity drawn in one; the same types `ashlar-bevy` uses for buildings.
pub use ashlar_bevy::{AshlarCustomSurface, CustomMaterial};
/// The people's data crate, re-exported so a game names `ashlar_people_bevy::ashlar_people::…`
/// and needs no second dependency pinned to the same version.
pub use ashlar_people;
/// Where on a person a thing is held or hung: a hand's grip, a hip, the back.
pub use ashlar_people::SocketId;
/// The cooked material a [`PersonMaterialRequest`] holds, and which shader it names.
pub use ashlar_people::cooked::{CookedMaterial, CookedStandard, MaterialKind};
/// Rigs, poses and clips, for a game that plays them on a spawned person.
pub use ashlar_people_anim as anim;
use bevy::{
    asset::embedded_asset,
    light::NotShadowCaster,
    mesh::morph::MeshMorphWeights,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::ShaderRef,
};
pub use cooked::{
    BodyAsset, BodyFeet, BodyLoader, GarmentAsset, GarmentLoader, HeadAsset, HeadLoader, MapLoader,
    PeopleStores, PersonAsset, PersonLoadError, PersonLoader, clip_of, standard_of,
};
pub use distant::DistantMaterial;
pub use dress::{
    CloseUp, DressPlugin, Dressing, Outfit, PersonBody, PersonFailed, PersonFile, PersonHead,
    PersonPart, PersonReady, PersonSocket, PersonSpawned, socket_named,
};
pub use drive::{
    Claim, Claims, DrivePeople, DrivePlugin, LookAt, Motion, PersonDrive, PersonReach, Reach,
    head_turn,
};
pub use gaze::EyeShapes;
pub use indoor::PeopleInteriorLightShare;
pub use levels::{
    LevelDistances, LevelPeople, LevelsPlugin, PartLevels, PeopleLevels, PeopleView, PersonLevel,
    Posed,
};
pub use materials::{
    AshlarPersonMaterials, DistantMaterialRequest, HeadFeature, MaterialOf, PersonMaps,
    PersonMaterialRequest, PersonMaterials, SkinVariant,
};
pub use person_build::PersonBuild;
pub use presence::{PersonNear, PresencePeople, PresencePlugin, PresenceSettings};
#[cfg(feature = "preview")]
pub use preview::{
    AshlarPeoplePreviewPlugin, CharacterClothRig, CharacterMaterialStores, ClothWind,
    STUDIO_FILL_DIRECTION, STUDIO_KEY_DIRECTION, STUDIO_RIM_DIRECTION, SimulatedCloth,
    SpawnedCharacter, StudioEnvironmentMap, baked_mesh_to_bevy_unskinned,
    generate_studio_hdr_cubemap, spawn_preview_person,
};
pub use sway::Sways;

/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our single-pass WESL skin shader.
pub type SkinMaterial = ExtendedMaterial<StandardMaterial, SkinExtension>;
/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our WESL hair shader.
pub type HairMaterial = ExtendedMaterial<StandardMaterial, HairExtension>;
/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our WESL eye shader.
pub type EyeMaterial = ExtendedMaterial<StandardMaterial, EyeExtension>;
/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our WESL cloth sheen shader.
pub type ClothMaterial = ExtendedMaterial<StandardMaterial, ClothExtension>;
/// A plain part of a person, a buckle, a boot, or a far person's merged mesh, drawn as the
/// standard material draws it with the rooms' bounce on it.
pub type IndoorMaterial = ExtendedMaterial<StandardMaterial, IndoorExtension>;

/// The prepass that [`SkinMaterial`] and [`EyeMaterial`] draw in: Bevy's standard prepass
/// with one change. Where Bevy writes 1 into the alpha of the normal prepass, it writes
/// 2/3, the mark [`ashlar_bevy::paint`] reads as a face, so a painted frame can spare the
/// skin and the eyes. Depth, normals, motion vectors and the alpha cut are Bevy's. It
/// binds nothing new and keeps the default vertex stage.
///
/// All of a person's skin is marked, the hands as well as the face, because a face is
/// drawn in the body's skin material. The teeth, the brows and the lashes are plain
/// standard materials and are not marked, nor is the hair.
pub const FACE_PREPASS: &str = "embedded://ashlar_people_bevy/face_prepass.wesl";

/// Packed single-UBO uniform for [`SkinExtension`].
#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default, PartialEq)]
pub struct SkinUniform {
    /// `(melanin, scatter, vellus_sheen, pore_relief)`, each in `0..=1`.
    pub params: Vec4,
    /// The rooms' bounce times [`PeopleInteriorLightShare`], linear RGB in `xyz`, cd/m².
    /// Zero adds nothing.
    pub indoor: Vec4,
}

/// Custom Bevy 0.20 `MaterialExtension` for biological human skin shading (1 UBO).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct SkinExtension {
    /// Packed skin & room-bounce uniform block.
    #[uniform(100)]
    pub uniform: SkinUniform,
}

impl SkinExtension {
    /// Creates a skin extension with `(melanin, scatter, vellus_sheen, pore_relief)`.
    #[must_use]
    pub const fn new(params: Vec4) -> Self {
        Self {
            uniform: SkinUniform {
                params,
                indoor: Vec4::ZERO,
            },
        }
    }
}

impl MaterialExtension for SkinExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/skin_sss.wesl".into()
    }

    /// Bevy's standard prepass, with the skin marked as a face; see [`FACE_PREPASS`].
    fn prepass_fragment_shader() -> ShaderRef {
        FACE_PREPASS.into()
    }
}

/// Packed single-UBO uniform for [`HairExtension`].
#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default, PartialEq)]
pub struct HairUniform {
    /// `(anisotropy, strand_jitter, root_darkening, back_light)`, each in `0..=1`.
    pub params: Vec4,
    /// Linear hair pigment in `rgb`; `w` is 1 for soft hashed edges, 0 for hard cutoff.
    pub tint: Vec4,
    /// The rooms' bounce times [`PeopleInteriorLightShare`], linear RGB in `xyz`, cd/m².
    /// Zero adds nothing.
    pub indoor: Vec4,
}

/// Custom Bevy 0.20 `MaterialExtension` for dual-lobe anisotropic hair shading (1 UBO).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct HairExtension {
    /// Packed hair & room-bounce uniform block.
    #[uniform(100)]
    pub uniform: HairUniform,
}

impl HairExtension {
    /// Creates a hair extension with strand params and pigment tint.
    #[must_use]
    pub const fn new(params: Vec4, tint: Vec4) -> Self {
        Self {
            uniform: HairUniform {
                params,
                tint,
                indoor: Vec4::ZERO,
            },
        }
    }
}

impl MaterialExtension for HairExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/hair_kajiya.wesl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/hair_prepass.wesl".into()
    }
}

/// Packed single-UBO uniform for [`EyeExtension`].
#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default, PartialEq)]
pub struct EyeUniform {
    /// `(refraction_depth, iris_radius_uv, unused, unused)`, both in the eye texture's UV.
    pub params: Vec4,
    /// The rooms' bounce times [`PeopleInteriorLightShare`], linear RGB in `xyz`, cd/m².
    /// Zero adds nothing.
    pub indoor: Vec4,
}

/// Custom Bevy 0.20 `MaterialExtension` for corneal parallax & wet eye sheen (1 UBO).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct EyeExtension {
    /// Packed eye & room-bounce uniform block.
    #[uniform(100)]
    pub uniform: EyeUniform,
}

impl EyeExtension {
    /// Creates an eye extension with `(refraction_depth, iris_radius_uv, 0, 0)`.
    #[must_use]
    pub const fn new(params: Vec4) -> Self {
        Self {
            uniform: EyeUniform {
                params,
                indoor: Vec4::ZERO,
            },
        }
    }
}

impl MaterialExtension for EyeExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/eye_wet.wesl".into()
    }

    /// Bevy's standard prepass, with the eye marked as a face; see [`FACE_PREPASS`].
    fn prepass_fragment_shader() -> ShaderRef {
        FACE_PREPASS.into()
    }
}

/// Packed single-UBO uniform for [`ClothExtension`].
#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default, PartialEq)]
pub struct ClothUniform {
    /// `(sheen_strength, unused, unused, unused)`.
    pub params: Vec4,
    /// The rooms' bounce times [`PeopleInteriorLightShare`], linear RGB in `xyz`, cd/m².
    /// Zero adds nothing.
    pub indoor: Vec4,
}

/// Custom Bevy 0.20 `MaterialExtension` for woven/velvet cloth grazing sheen (1 UBO).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct ClothExtension {
    /// Packed cloth & room-bounce uniform block.
    #[uniform(100)]
    pub uniform: ClothUniform,
}

impl ClothExtension {
    /// Creates a cloth extension with `(sheen_strength, 0, 0, 0)`.
    #[must_use]
    pub const fn new(params: Vec4) -> Self {
        Self {
            uniform: ClothUniform {
                params,
                indoor: Vec4::ZERO,
            },
        }
    }
}

impl MaterialExtension for ClothExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/cloth_sheen.wesl".into()
    }
}

/// Packed single-UBO uniform for [`IndoorExtension`].
#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default, PartialEq)]
pub struct IndoorUniform {
    /// The rooms' bounce times [`PeopleInteriorLightShare`], linear RGB in `xyz`, cd/m².
    /// Zero adds nothing.
    pub indoor: Vec4,
}

/// The [`IndoorMaterial`]'s extension: the rooms' bounce, and nothing else (1 UBO).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct IndoorExtension {
    /// Packed room-bounce uniform block.
    #[uniform(100)]
    pub uniform: IndoorUniform,
}

impl MaterialExtension for IndoorExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/plain_indoor.wesl".into()
    }
}

/// The systems that pose people, in `Update`. Order a system after it to read the pose.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AnimatePeople;

/// Registers the people's materials and shaders, cooked asset loaders, spawning/dressing,
/// driving, LOD levels, 3D proximity presence, motion-vector-safe skinning, and animation.
#[derive(Default)]
pub struct AshlarPeoplePlugin;

impl Plugin for AshlarPeoplePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "skin_sss.wesl");
        embedded_asset!(app, "hair_kajiya.wesl");
        embedded_asset!(app, "hair_prepass.wesl");
        embedded_asset!(app, "face_prepass.wesl");
        embedded_asset!(app, "eye_wet.wesl");
        embedded_asset!(app, "cloth_sheen.wesl");
        embedded_asset!(app, "plain_indoor.wesl");
        app.add_plugins((
            DressPlugin,
            DrivePlugin,
            LevelsPlugin,
            PresencePlugin,
            skins::FirstFrameSkinsPlugin,
            shapes::LastFrameShapesPlugin,
            MaterialPlugin::<SkinMaterial>::default(),
            MaterialPlugin::<HairMaterial>::default(),
            MaterialPlugin::<EyeMaterial>::default(),
            MaterialPlugin::<ClothMaterial>::default(),
            MaterialPlugin::<IndoorMaterial>::default(),
            indoor::IndoorPlugin,
        ))
        .add_plugins(AnimatePlugin)
        .add_systems(Update, thin_shadows.after(dress::swap_heads));
    }
}

/// Poses each spawned person from their [`PersonAnimation`] in [`AnimatePeople`], on level
/// ground unless a [`PeopleGroundPlugin`] gives them the game's, and gives each the
/// [`PersonBuild`] their body measures when they are spawned.
#[derive(Default)]
pub struct AnimatePlugin;

impl Plugin for AnimatePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                animate_people::<LevelGround>
                    .in_set(AnimatePeople)
                    .run_if(not(resource_exists::<GroundOfPeople>)),
                person_build::measure_people
                    .after(dress::spawn_bodies)
                    .before(levels::LevelPeople)
                    .before(AnimatePeople),
            ),
        );
    }
}

/// The ground people's feet stand on, as a game knows it: its terrain and its floors.
///
/// [`PeopleGroundPlugin`] asks it about the ground under each foot a clip has down.
pub trait PeopleGround: Send + Sync + 'static {
    /// The height of the ground under `at` and its upward normal, where `at.y` says which
    /// of several stacked floors is meant. `None` where the ground there is not known, or
    /// the game has no heights: a foot then stands level with the person's root.
    fn ground(&self, at: Vec3) -> Option<(f32, Vec3)>;
}

/// Holds the feet of people at street detail on the ground of the game's resource `G`.
///
/// Each frame the feet a clip has down are asked of `G`'s
/// [`ground`](PeopleGround::ground), at the height of the person's root, and
/// stood on what it answers: a foot over a step is lifted onto it, and over lower ground
/// the pelvis is let down so the foot reaches it. The root stays where the driver put it.
/// Ground more than the person's [`PersonBuild::foot_ground`] above or below the root is
/// taken to be something else, a wall's top or a drop, and the foot stays level with the
/// root there, as it does where `G` answers that it is level or does not know. Without this plugin, or before
/// `G` is inserted, every foot stands level with the root.
///
/// Add it beside [`AshlarPeoplePlugin`] or [`AnimatePlugin`], once.
pub struct PeopleGroundPlugin<G>(std::marker::PhantomData<fn() -> G>);

impl<G> Default for PeopleGroundPlugin<G> {
    fn default() -> Self {
        Self(std::marker::PhantomData)
    }
}

impl<G: PeopleGround + Resource> Plugin for PeopleGroundPlugin<G> {
    fn build(&self, app: &mut App) {
        assert!(
            !app.world().contains_resource::<GroundOfPeople>(),
            "people stand on one ground: a second PeopleGroundPlugin was added"
        );
        app.insert_resource(GroundOfPeople).add_systems(
            Update,
            animate_people::<G>
                .in_set(AnimatePeople)
                .run_if(resource_exists::<GroundOfPeople>),
        );
    }
}

/// Says a [`PeopleGroundPlugin`] poses people, in place of [`AnimatePlugin`]'s level ground.
#[derive(Resource)]
struct GroundOfPeople;

/// Level ground everywhere: the ground [`AnimatePlugin`] poses people on. Never inserted.
#[derive(Resource)]
struct LevelGround;

impl PeopleGround for LevelGround {
    fn ground(&self, _: Vec3) -> Option<(f32, Vec3)> {
        None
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
    /// The skin that carries the face's shapes, the head's, with its [`MeshMorphWeights`].
    /// On a person spawned with no head it is the root, which has none.
    pub body_entity: Entity,
    /// Optional 3D eyelash [`Entity`] whose `eyeBlinkLeft/Right` morphs sync with the body.
    pub eyelash_entity: Option<Entity>,
    /// Ordered runtime morph target names (e.g. `ARKit` expression names).
    pub morph_names: Vec<String>,
    /// The head's other parts that carry the face's shapes, each with the names of its
    /// shapes in order: the lower teeth and the tongue, which drop with `jawOpen`, the
    /// brows and the beard. Each shape is given the weight the skin's of the same name has.
    pub shaped_parts: Vec<(Entity, Vec<String>)>,
}

/// Procedural idle/breathing/blinking/clip animation component.
#[derive(Component, Debug)]
#[require(PoseMemory)]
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
    /// How far the head is turned from where the clip has it, to look at something:
    /// to the person's left and downward, in radians. The neck takes two fifths of it, and
    /// the eyes, which turn first, make up what the head has not turned yet.
    pub look: Vec2,
    /// How much of the clip's own turn of the head the look takes off, from 0 to 1. At 0
    /// the head is turned by `look` from wherever the clip has it, and a clip that stands
    /// with the trunk turned aside looks past what it is asked to look at. At 1 the face
    /// comes round to `look` from the way the person faces, whichever way the clip
    /// stands them. The head takes off the turn a clip holds, its stance, and leaves the
    /// quick part of what the clip does with the head, a nod or the swing of a blow; the
    /// eyes make up at once what the head has not turned and what it cannot. A pose
    /// that turns the face further from ahead than a neck answers, a roll or somebody
    /// lying down, is looked from as at 0. A [`PersonDrive`] that looks at a point sets
    /// it to how far its look has taken hold. It asks a measured skeleton with a head;
    /// without one it changes nothing.
    pub look_over_clip: f32,
    /// Active full-face `ARKit` expression preset.
    pub expression: ExpressionPreset,
}

/// Weights of a person's face's shapes by name, laid over their [`ExpressionPreset`], on
/// the person's root.
///
/// Each weight is added to what the preset gives that shape, blinks included, and to
/// what the clip being played gives it, and held to 1. A driver that has a face of its
/// own in mind, a scene's expression or a mouth that moves with a line, writes it here
/// each frame. Only the shapes the person's head was cooked with move: at street detail
/// that is the two that blink. Past street detail no shape moves.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct PersonFace(pub Vec<(String, f32)>);

impl PersonFace {
    /// The weight laid on the shape called `name`.
    #[must_use]
    pub fn weight(&self, name: &str) -> f32 {
        self.0
            .iter()
            .filter(|(shape, _)| shape == name)
            .map(|(_, weight)| *weight)
            .sum()
    }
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
            look: Vec2::ZERO,
            look_over_clip: 0.0,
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

/// On a person not posed since they were spawned or last hidden: they are posed the
/// first frame they are drawn, whatever their level of detail says, so nobody is drawn
/// in their bones' rest or in a pose from before they were hidden.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Unposed;

/// The measured skeleton of a spawned person, on the person's root entity.
///
/// A game retargets motion against it with [`anim::retarget`] and puts the clips in a
/// [`PersonClips`] beside it. Feet held on the ground and hands put somewhere by a
/// [`PersonReach`] need it.
#[derive(Component, Clone, Debug)]
pub struct PersonRig(pub anim::Rig);

/// The clips a spawned person can play, on the person's root entity: compressed, and
/// shared through an `Arc` by everybody on one body, so a clone is a count and no copy.
#[derive(Component, Clone, Debug, Default)]
pub struct PersonClips(pub Arc<anim::MotionBank>);

impl PersonClips {
    /// Compresses a [`anim::ClipSet`] into a shared [`anim::MotionBank`].
    #[must_use]
    pub fn from_set(set: &anim::ClipSet) -> Self {
        Self(Arc::new(anim::MotionBank::from_clip_set(set)))
    }
}

/// Which feet each of a person's clips has down, and the lock that holds a foot that is
/// down where it was put down, on the person's root beside their [`PersonRig`].
///
/// A spawned person whose body has a skeleton to measure is given one. At street detail
/// each frame their pose is held to the ground by it: see [`anim::FootLock`] and
/// [`PeopleGroundPlugin`]. A clip it has no contacts for, one a game put in their
/// [`PersonClips`] itself, is played with the feet where the clip has them.
#[derive(Component, Clone, Debug)]
pub struct PersonFeet {
    /// Each clip's feet, by the clip's name: the body's, shared by everybody on it.
    pub contacts: Arc<BTreeMap<String, anim::Contacts>>,
    /// The feet held this frame.
    pub lock: anim::FootLock,
}

impl PersonFeet {
    /// The feet of a body, nothing held yet.
    #[must_use]
    pub fn of(body: &cooked::BodyFeet) -> Self {
        Self {
            contacts: Arc::clone(&body.contacts),
            lock: anim::FootLock::default(),
        }
    }

    /// How far down each foot is in `clip` at `time`, or `None` for a clip it does not
    /// know.
    #[must_use]
    pub fn down(&self, clip: &str, time: f32) -> Option<[f32; 2]> {
        self.contacts.get(clip).map(|contacts| contacts.at(time))
    }
}

/// On a person's root: only the body, the hair's volume and the garments cast shadows.
///
/// Lashes, brows, eyes, teeth, hair cards, buttons, buckles and laces are then left out
/// of every shadow pass. At a few metres their shadows cannot be told from none, and
/// they are most of a person's draws and, with the hair cards, a third of the triangles.
/// A garment or a close-up head put on later is held to the same.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ThinShadows;

/// The parts of a person whose shadows [`ThinShadows`] drops, by a word in their name.
const SHADOWLESS: [&str; 13] = ashlar_people::cooked::part_names::THIN_SHADOW;

/// Whether a part of that name still casts a shadow under [`ThinShadows`].
#[must_use]
pub fn casts_thin_shadow(name: &str) -> bool {
    !SHADOWLESS.iter().any(|word| name.contains(word))
}

#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
pub(crate) fn thin_shadows(
    mut commands: Commands,
    added_people: Query<Entity, Added<ThinShadows>>,
    thin_roots: Query<(), With<ThinShadows>>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    parts: Query<&Name, (With<Mesh3d>, Without<NotShadowCaster>)>,
    new_parts: Query<(Entity, &Name), (Added<Mesh3d>, Without<NotShadowCaster>)>,
) {
    // Every part of a person who has just been given `ThinShadows`.
    for person in &added_people {
        for part in children.iter_descendants(person) {
            if let Ok(name) = parts.get(part)
                && !casts_thin_shadow(name.as_str())
            {
                commands.entity(part).try_insert(NotShadowCaster);
            }
        }
    }
    // A part spawned this frame under somebody who has it: a garment, a close-up head.
    for (part, name) in &new_parts {
        if casts_thin_shadow(name.as_str()) {
            continue;
        }
        let mut cursor = part;
        while let Ok(parent) = parents.get(cursor) {
            let up = parent.parent();
            if thin_roots.contains(up) {
                commands.entity(part).try_insert(NotShadowCaster);
                break;
            }
            cursor = up;
        }
    }
}

/// The name the animation knows a bone by, whatever the skeleton calls it.
#[must_use]
pub fn known_bone_name(name: &str) -> &'static str {
    match name {
        "Root" => "Root",
        "hips" | "pelvis" => "pelvis",
        "spine_01" => "spine_01",
        "spine_02" => "spine_02",
        "spine_03" | "chest" => "spine_03",
        "neck" | "neck_01" => "neck_01",
        "head" => "head",
        "jaw" => "jaw",
        "eye_l" => "eye_l",
        "eye_r" => "eye_r",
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

/// A hash of `entity` in `0.0..1.0`, so people in a crowd do not blink together.
fn entity_unit_hash(entity: Entity, salt: u32) -> f32 {
    let mut h = entity.index_u32().wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65_536.0
}

/// Poses reused from person to person, so posing allocates nothing once warm.
#[derive(Default)]
pub(crate) struct AnimateScratch {
    pose: anim::Pose,
    old_pose: anim::Pose,
    blended_pose: anim::Pose,
    blink_clock: f32,
    /// How far each of a person's sways is left behind this frame, along the character's
    /// axes as the character rests, in metres.
    swayed: Vec<Vec3>,
}

/// What a person stands in with no clip: each bone's relaxed rotation, and which bones
/// breathe and drift, measured once from their bones.
#[derive(Clone, Debug, Default)]
struct Stand {
    pose: anim::Pose,
    spine_01: Option<usize>,
    spine_03: Option<usize>,
    neck: Option<usize>,
    head: Option<usize>,
    eyes: [Option<usize>; 2],
}

/// Secondary motion for an optional pair of shaped-part targets,
/// hairSweepLeft (+X) and hairSweepRight (-X). Positive head yaw
/// swings the nape towards -X, so a trailing lock is displaced to +X.
#[derive(Debug, Clone, Copy, Default)]
struct LockMotion {
    last: Option<Quat>,
    angle: f32,
    speed: f32,
}

impl LockMotion {
    fn advance(&mut self, facing: Quat, dt: f32) -> f32 {
        let previous = self.last.replace(facing);
        if let Some(old) = previous
            && dt > 0.
            && dt <= 0.15
        {
            let impulse = (old.inverse() * facing).to_scaled_axis().y;
            if impulse.abs() < 0.8 {
                // A critically damped spring's exact solution over the
                // time step. Integrate a steady turn over that interval,
                // keeping the same response at different render rates.
                let rate = 13.;
                let decay = (-rate * dt).exp();
                let target = impulse / (dt * rate);
                let offset = self.angle - target;
                let slope = self.speed + rate * offset;
                self.angle = target + (offset + slope * dt) * decay;
                self.speed = (self.speed - slope * rate * dt) * decay;
                return (self.angle * 3.5).clamp(-1., 1.);
            }
        }
        // First frame, teleport, long cull gap or a still capture.
        self.angle = 0.;
        self.speed = 0.;
        0.
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;

    #[test]
    fn turn_then_settle() {
        let sample = |hz: u16| {
            let mut motion = LockMotion::default();
            let dt = 1. / f32::from(hz);
            assert_eq!(motion.advance(Quat::IDENTITY, dt), 0.);
            let mut result = 0.;
            for tick in 1..=hz / 2 {
                result = motion.advance(Quat::from_rotation_y(f32::from(tick) * dt), dt);
            }
            let held = Quat::from_rotation_y(0.5);
            for _ in 0..hz {
                motion.advance(held, dt);
            }
            assert!(motion.angle.abs() < 0.0001);
            assert_eq!(motion.advance(Quat::from_rotation_y(-2.), dt), 0.);
            assert!(motion.advance(Quat::from_rotation_y(-2.04), dt) < 0.);
            assert_eq!(motion.advance(held, 0.5), 0.);
            result
        };
        let low = sample(30);
        assert!((0.2..0.3).contains(&low));
        assert!((low - sample(120)).abs() < 0.001);
    }
}

/// What the library keeps of a person's pose from one frame to the next, on their root.
/// It comes with their [`PersonAnimation`] and goes with them.
#[derive(Component, Clone, Debug, Default)]
pub(crate) struct PoseMemory {
    locks: LockMotion,
    has_locks: bool,
    /// The weight of each of their [`Sways`], in that order.
    swings: Vec<sway::Swing>,
    /// The look the head has turned to, following [`PersonAnimation::look`] over
    /// [`HEAD_LOOK_SMOOTH`]; `None` until they are posed near.
    head_look: Option<Vec2>,
    /// The turn their clip holds the face at, which follows what the clip does with it
    /// over [`STANCE_SMOOTH`]; `None` while no look is over the clip.
    stance: Option<Vec2>,
    /// Whether they were posed last time and have not been hidden since.
    posed: bool,
    /// The clip they were in when last posed; `None` at rest.
    clip: Option<String>,
    /// The pose they were last drawn in, before the feet and the hands, and the one
    /// before it, `since` seconds apart.
    last: anim::Pose,
    before: anim::Pose,
    gap: f32,
    has_before: bool,
    /// Seconds since they were last posed.
    since: f32,
    /// What is left of a change of clip made with no [`Leaving`].
    blend: anim::InertialBlend,
    stand: Option<Stand>,
}

/// How long the head takes to come round to a new look, seconds: the time constant it
/// follows [`PersonAnimation::look`] by. The eyes go at once.
const HEAD_LOOK_SMOOTH: f32 = 0.14;

/// How long a clip holds the face turned before the turn is its stance, seconds: the
/// time constant a look over the clip follows the clip's turn by. A look takes a stance
/// off the head. A turn that is over sooner, the swing of a blow or a nod, is the
/// clip's own to make: a head that answered it would trail it, and swing the other way
/// when it was over.
const STANCE_SMOOTH: f32 = 0.6;

/// How far a clip turns a face from ahead and a look over the clip still answers all of
/// the turn, radians, and how far it turns it before the look answers none of it. Past
/// the second somebody is rolling, lying down or turned away, and no neck brings the
/// face round.
const STANCE_ANSWERED: (f32, f32) = (0.9, 1.4);

/// Over how many seconds a change of clip made with no [`Leaving`], a cut, is blended
/// away from the pose the person was in.
pub const CUT_BLEND: f32 = 0.3;

/// A person's stand, read from their bones.
fn stand_of(person: &AshlarPerson, bones: &Query<(&BoneRestPose, &mut Transform)>) -> Stand {
    let mut stand = Stand::default();
    for &bone in person.bone_entities.values() {
        let Ok((rest, _)) = bones.get(bone) else {
            continue;
        };
        if stand.pose.rotations.len() <= rest.index {
            stand.pose.rotations.resize(rest.index + 1, Quat::IDENTITY);
        }
        stand.pose.rotations[rest.index] = rest.relaxed;
        let index = Some(rest.index);
        match rest.name {
            "pelvis" => stand.pose.pelvis_offset = rest.relaxed_offset,
            "spine_01" => stand.spine_01 = index,
            "spine_03" => stand.spine_03 = index,
            "neck_01" => stand.neck = index,
            "head" => stand.head = index,
            "eye_l" => stand.eyes[0] = index,
            "eye_r" => stand.eyes[1] = index,
            _ => {}
        }
    }
    stand
}

/// Turns the bone at `index` of `pose` by `over`, after what it has.
fn turn(pose: &mut anim::Pose, index: Option<usize>, over: Quat) {
    if let Some(rotation) = index.and_then(|index| pose.rotations.get_mut(index)) {
        *rotation *= over;
    }
}

/// How far `pose` has the face turned from the way the person faces, to their left and
/// downward, in radians: the turn of the trunk and the neck together with the head's own.
/// It is what a look can answer of the turn, all of it up to the first of
/// [`STANCE_ANSWERED`] from ahead and none past the second. `None` on a skeleton with no
/// head, or a pose that is not of it.
fn face_turn(rig: &anim::Rig, pose: &anim::Pose) -> Option<Vec2> {
    let head = rig.head.filter(|_| pose.rotations.len() >= rig.len())?;
    // A person faces `+Z`, and their left is `+X`.
    let faces = pose.world(rig, head) * Vec3::Z;
    let from_ahead = faces.z.clamp(-1.0, 1.0).acos();
    let past = ((from_ahead - STANCE_ANSWERED.0) / (STANCE_ANSWERED.1 - STANCE_ANSWERED.0))
        .clamp(0.0, 1.0);
    let answered = 1.0 - past * past * (3.0 - 2.0 * past);
    Some(Vec2::new(faces.x.atan2(faces.z), -faces.y.clamp(-1.0, 1.0).asin()) * answered)
}

/// A leg turning from a long stride to a stand sweeps its foot through an
/// arc below both poses. Keep the heel and ball above their lower endpoint
/// until the terrain and foot locks take over. Never flatten a lifted foot.
fn clear_floor(rig: &anim::Rig, from: &anim::Pose, to: &anim::Pose, pose: &mut anim::Pose) {
    for side in anim::Side::BOTH {
        let leg = rig.leg(side);
        let f = anim::feet::foot(rig, pose, side);
        let low = rig.ankle_height();
        let ball = leg.tip.map_or(f.ball.y, |i| rig.bind(i).y);
        if f.ankle.y >= low && f.ball.y >= ball {
            continue;
        }
        let a = anim::feet::foot(rig, from, side);
        let b = anim::feet::foot(rig, to, side);
        let heel = low.min(a.ankle.y).min(b.ankle.y) - f.ankle.y;
        let toe = ball.min(a.ball.y).min(b.ball.y) - f.ball.y;
        let lift = heel.max(toe);
        if lift <= 0.0001 {
            continue;
        }
        let hip = pose.position(rig, leg.upper);
        let knee = pose.position(rig, leg.lower);
        let bend = (knee - hip)
            .reject_from(f.ankle - hip)
            .normalize_or(pose.world(rig, rig.pelvis) * Vec3::Z);
        let foot = pose.world(rig, leg.end);
        let toes = leg.tip.map_or(foot, |i| pose.world(rig, i));
        pose.place_foot(rig, side, f.ankle + Vec3::Y * lift, foot, toes, bend);
    }
}

/// Where the ground under a foot at `at` is, for a person whose root is at height `y`:
/// what `ground` answers, unless that is further from `y` than `within`.
fn foot_ground(ground: &dyn PeopleGround, at: Vec3, y: f32, within: f32) -> (f32, Vec3) {
    match ground.ground(Vec3::new(at.x, y, at.z)) {
        Some((height, normal)) if (height - y).abs() <= within => {
            (height, normal.normalize_or(Vec3::Y))
        }
        _ => (y, Vec3::Y),
    }
}

/// The grip of a hand in character space: the point `grip` puts it at from `bone`, or the
/// bone's own place with none.
fn grip_point(rig: &anim::Rig, pose: &anim::Pose, bone: usize, grip: Vec3) -> Vec3 {
    let frame = pose.world(rig, bone) * rig.bind_world_rotation(bone);
    pose.position(rig, bone) + frame * grip
}

/// Bends the arm on `side` so the grip, `grip` from bone `bone`, goes `weight` of the way
/// to `target`, in character space. The elbow stays on the side of the shoulder-to-wrist
/// line the pose has it.
fn reach(
    rig: &anim::Rig,
    pose: &mut anim::Pose,
    side: anim::Side,
    (bone, grip): (usize, Vec3),
    target: Vec3,
    weight: f32,
) {
    let arm = rig.arm(side);
    let was = [pose.rotations[arm.upper], pose.rotations[arm.lower]];
    let shoulder = pose.position(rig, arm.upper);
    let elbow = pose.position(rig, arm.lower);
    let wrist = pose.position(rig, arm.end);
    let bend = (elbow - shoulder).reject_from(wrist - shoulder);
    // The grip is off the wrist, and turns with the forearm: a few rounds put it there.
    for _ in 0..3 {
        let off = grip_point(rig, pose, bone, grip) - pose.position(rig, arm.end);
        pose.reach_hand(rig, side, target - off, None, bend, 1.0);
    }
    if weight < 1.0 {
        pose.rotations[arm.upper] = was[0].slerp(pose.rotations[arm.upper], weight);
        pose.rotations[arm.lower] = was[1].slerp(pose.rotations[arm.lower], weight);
    }
}

/// Poses every person who is drawn, from their clip or their stand, then holds their feet
/// on the ground `G` gives, puts their hands where a [`PersonReach`] says, turns their head
/// and eyes to their look, and moves their face's shapes.
///
/// - A change of clip with a [`Leaving`] is the driver's crossfade, eased. One without, a
///   cut, is blended over [`CUT_BLEND`] from the pose the person was in, by
///   [`anim::InertialBlend`], so a person is never drawn jumping from one pose to another.
/// - The head follows the look over [`HEAD_LOOK_SMOOTH`]; the eyes turn at once, by what
///   the head has not turned yet, so they rest on what is looked at: on one part of it
///   and then another, as eyes go about a face. Eyes with no bones are turned by the
///   body's [`EyeShapes`], and the lids follow by the skin's shapes of the same names.
///   With [`PersonAnimation::look_over_clip`] the turn the clip holds the face at is
///   taken off the look first, so the face comes round to it from a stance that is
///   turned aside. The stance follows the clip over [`STANCE_SMOOTH`], so a quick turn
///   is left to the clip, and a pose past [`STANCE_ANSWERED`] from ahead is not
///   answered.
/// - Each person blinks on a clock of their own while their animation plays, every 3 to
///   4.6 s, so a crowd does not blink together; with the clock held, as a still holds it,
///   the blinks go by the animation's time.
/// - A clip that moves the face's shapes moves them: each is added to what the
///   [`ExpressionPreset`] and a [`PersonFace`] give it. One that blinks has its own blinks,
///   and the clock gives none while it plays.
/// - A bone's transform is written only when it differs from what is there, and any
///   difference at all is written, so a pose held still marks nothing as changed and slow
///   motion never steps.
#[allow(
    clippy::type_complexity,
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    reason = "a Bevy system's query is what it reads of a person; one pass over a person's \
              bones and shapes"
)]
pub(crate) fn animate_people<G: PeopleGround + Resource>(
    time: Res<Time>,
    ground: Option<Res<G>>,
    mut commands: Commands,
    mut scratch: Local<AnimateScratch>,
    mut chars: Query<
        (
            (Entity, Ref<AshlarPerson>, Option<&Transform>),
            (Option<&Visibility>, Has<Unposed>),
            (&mut PersonAnimation, &mut PoseMemory),
            Option<&PersonClips>,
            Option<&InheritedVisibility>,
            Option<&Posed>,
            Option<&PersonLevel>,
            Option<&PersonFace>,
            (
                Option<&PersonRig>,
                Option<&mut PersonFeet>,
                Option<&PersonReach>,
                Option<&PersonBuild>,
                Option<&EyeShapes>,
                Option<&Sways>,
            ),
        ),
        Without<BoneRestPose>,
    >,
    sockets: Query<(&Transform, &ChildOf), Without<BoneRestPose>>,
    mut bones: Query<(&BoneRestPose, &mut Transform)>,
    stood: Query<&GlobalTransform, With<BoneRestPose>>,
    mut mesh_morphs: Query<&mut MeshMorphWeights>,
) {
    let dt = time.delta_secs();
    let ground = ground.as_deref().map(|ground| ground as &dyn PeopleGround);
    scratch.blink_clock += dt;
    let look_alpha = if dt > 0.0 {
        1.0 - (-dt / HEAD_LOOK_SMOOTH).exp()
    } else {
        1.0
    };
    let stance_alpha = if dt > 0.0 {
        1.0 - (-dt / STANCE_SMOOTH).exp()
    } else {
        1.0
    };

    for (
        (person, ch, root),
        (visibility, unposed),
        (mut anim, mut memory),
        clips,
        shown,
        posed,
        level,
        face,
        (rig, mut feet, reaching, build, eye_shapes, sways),
    ) in &mut chars
    {
        if anim.playing {
            anim.time += dt;
        }
        memory.since += dt;
        if ch.is_changed() {
            memory.has_locks = ch
                .shaped_parts
                .iter()
                .any(|(_, names)| names.iter().any(|name| name == "hairSweepLeft"));
            memory.locks = LockMotion::default();
            memory.swings.clear();
            memory.stand = None;
            memory.posed = false;
        }
        // A person nobody can see keeps the pose they had: moving fifty bones marks
        // fifty transforms and every skin under them as changed. So does one the levels
        // leave out this frame, being far off or out of the camera's view. One hidden
        // this frame is posed afresh the first frame they are drawn again.
        let hidden = visibility == Some(&Visibility::Hidden);
        let skipped =
            shown.is_some_and(|shown| !shown.get()) || posed.is_some_and(|posed| !posed.0);
        if hidden || (skipped && !unposed) {
            memory.locks = LockMotion::default();
            memory.swings.clear();
            if hidden && !unposed {
                commands.entity(person).try_insert(Unposed);
            }
            if hidden {
                memory.posed = false;
                memory.head_look = None;
                memory.stance = None;
            }
            if let Some(feet) = feet.as_mut() {
                feet.lock.reset();
            }
            continue;
        }
        if unposed {
            commands.entity(person).try_remove::<Unposed>();
        }
        let step = memory.since;
        memory.since = 0.0;
        // Past street detail nobody sees a face: no look, no blink and no shapes, and the
        // clip has the feet and the hands.
        let near = level.is_none_or(|level| *level == PersonLevel::Street);
        let t = anim.time;
        let breathe = (t * 1.35).sin();

        // Eyes with no bones are turned by their shapes, where the body has them.
        let shaped_eyes = eye_shapes.filter(|_| {
            near && rig.is_none_or(|rig| {
                anim::Side::BOTH
                    .iter()
                    .all(|side| rig.0.eye(*side).is_none())
            })
        });

        // A clip, when the person has the one asked for, is the whole pose, and the feet
        // it has down are those of the clips it is made of.
        let clip = anim
            .clip
            .as_deref()
            .and_then(|name| clips.and_then(|clips| clips.0.get(name)));
        let leaving = anim.leaving.as_ref().and_then(|leaving| {
            let old = clips?.0.get(&leaving.clip)?;
            let x = leaving.progress.clamp(0.0, 1.0);
            // Eased, so the change neither starts nor ends with a jerk.
            Some((old, leaving.time, x * x * (3.0 - 2.0 * x)))
        });

        let s = &mut *scratch;
        if let Some(clip) = clip {
            clip.sample_into(t, &mut s.pose);
            if let Some((old, at, x)) = leaving {
                old.sample_into(at, &mut s.old_pose);
                s.old_pose.blend_into(&s.pose, x, &mut s.blended_pose);
                if near
                    && let (Some(rig), Some(feet)) = (rig, feet.as_ref())
                    && feet.contacts.contains_key(&old.name)
                    && feet.contacts.contains_key(&clip.name)
                {
                    clear_floor(&rig.0, &s.old_pose, &s.pose, &mut s.blended_pose);
                }
                s.pose.copy_from(&s.blended_pose);
            }
        } else {
            // Standing at rest, with breath and a head that drifts.
            let stand = memory.stand.get_or_insert_with(|| stand_of(&ch, &bones));
            s.pose.copy_from(&stand.pose);
            turn(
                &mut s.pose,
                stand.spine_01,
                Quat::from_rotation_x(0.014 * breathe),
            );
            turn(
                &mut s.pose,
                stand.spine_03,
                Quat::from_rotation_x(0.018 * breathe),
            );
            turn(
                &mut s.pose,
                stand.neck,
                Quat::from_rotation_y(0.05 * (t * 0.55).sin()),
            );
            let micro_saccade = ((t * 2.7).sin() * (t * 1.13).cos()).powi(3) * 0.025;
            turn(
                &mut s.pose,
                stand.head,
                Quat::from_rotation_y(0.09 * (t * 0.55).sin() + micro_saccade)
                    * Quat::from_rotation_x(0.025 * (t * 0.85).cos()),
            );
        }

        // A cut is blended away from the pose last drawn; a crossfade the driver runs is
        // not, nor is the first pose after they were hidden.
        let name = clip.map(|clip| clip.name.as_str());
        let faded = leaving.is_some_and(|(old, ..)| memory.clip.as_deref() == Some(&old.name));
        if memory.posed && memory.clip.as_deref() != name && !faded {
            let PoseMemory {
                last,
                before,
                gap,
                has_before,
                blend,
                ..
            } = &mut *memory;
            blend.transition(
                last,
                (*has_before).then_some(&*before),
                *gap,
                &s.pose,
                CUT_BLEND,
            );
        }
        if !memory.posed {
            memory.blend = anim::InertialBlend::default();
        }
        memory.blend.apply(&mut s.pose, step);
        if memory.clip.as_deref() != name {
            memory.clip = name.map(ToOwned::to_owned);
        }
        {
            let PoseMemory {
                last,
                before,
                gap,
                has_before,
                posed: was_posed,
                ..
            } = &mut *memory;
            std::mem::swap(last, before);
            last.copy_from(&s.pose);
            *has_before = *was_posed;
            *gap = step;
            *was_posed = true;
        }

        // Near, the feet that are down are held where they were put down, on the ground.
        let down = feet.as_deref().zip(clip).and_then(|(feet, clip)| {
            let now = feet.down(&clip.name, t)?;
            match leaving {
                Some((old, at, x)) => {
                    let was = feet.down(&old.name, at)?;
                    Some([0, 1].map(|side| was[side] + (now[side] - was[side]) * x))
                }
                None => Some(now),
            }
        });
        match (rig.zip(root), feet.as_mut(), down) {
            (Some((rig, root)), Some(feet), Some(down)) if near => {
                let yaw = root.rotation.to_euler(EulerRot::YXZ).0;
                let placed = (root.translation, yaw);
                match ground {
                    Some(ground) => {
                        let y = root.translation.y;
                        let within = PersonBuild::or_person(build).foot_ground;
                        feet.lock
                            .hold_on_ground(&rig.0, &mut s.pose, placed, down, dt, |at| {
                                foot_ground(ground, at, y, within)
                            });
                    }
                    None => feet.lock.hold(&rig.0, &mut s.pose, placed, down, dt),
                }
            }
            (_, Some(feet), _) => feet.lock.reset(),
            _ => {}
        }

        // Near, a hand a driver puts somewhere goes there.
        if near
            && let (Some(rig), Some(root), Some(reaching)) = (rig, root, reaching)
            && s.pose.rotations.len() >= rig.0.len()
        {
            for side in anim::Side::BOTH {
                let Some(hand) = reaching.hand(side).filter(|hand| hand.weight > 0.0) else {
                    continue;
                };
                let socket = match side {
                    anim::Side::Right => SocketId::HandGripR,
                    anim::Side::Left => SocketId::HandGripL,
                };
                let grip = ch
                    .socket_entities
                    .get(&socket)
                    .and_then(|socket| sockets.get(*socket).ok())
                    .and_then(|(at, parent)| {
                        let (bone, _) = bones.get(parent.parent()).ok()?;
                        Some((bone.index, at.translation))
                    })
                    .filter(|(bone, _)| *bone < s.pose.rotations.len())
                    .unwrap_or((rig.0.arm(side).end, Vec3::ZERO));
                let target = root.rotation.inverse() * (hand.at - root.translation);
                reach(
                    &rig.0,
                    &mut s.pose,
                    side,
                    grip,
                    target,
                    hand.weight.min(1.0),
                );
            }
        }

        // A look that is over the clip brings the face round to where it points, so what
        // the clip has turned the face by is taken off it. The head takes off the turn
        // the clip holds, its stance, and leaves the clip the quick part of what it does
        // with the head. The eyes make up the rest at once.
        let over_clip = anim.look_over_clip.clamp(0.0, 1.0);
        let clip_turn = rig
            .filter(|_| near && over_clip > 0.0)
            .and_then(|rig| face_turn(&rig.0, &s.pose))
            .unwrap_or(Vec2::ZERO)
            * over_clip;
        let stance = if near && over_clip > 0.0 {
            let stance = memory.stance.get_or_insert(clip_turn);
            *stance = stance.lerp(clip_turn, stance_alpha);
            *stance
        } else {
            memory.stance = None;
            Vec2::ZERO
        };
        let head_look = if near {
            let wanted = if over_clip > 0.0 {
                (anim.look - stance).clamp(
                    Vec2::new(-drive::HEAD_TURN, -drive::HEAD_TIP),
                    Vec2::new(drive::HEAD_TURN, drive::HEAD_TIP),
                )
            } else {
                anim.look
            };
            let look = memory.head_look.get_or_insert(wanted);
            *look = look.lerp(wanted, look_alpha);
            *look
        } else {
            memory.head_look = None;
            Vec2::ZERO
        };
        // Eyes that look at somebody go from one part of their face to another.
        let eye_look = if !near {
            Vec2::ZERO
        } else if anim.look == Vec2::ZERO && over_clip <= 0.0 {
            anim.look - head_look
        } else {
            anim.look - clip_turn - head_look + gaze::rests(entity_unit_hash(person, 3), t)
        };

        let mut lid_follow = anim::EyeLidFollow::default();
        if let Some(rig) = rig {
            if near && eye_look != Vec2::ZERO {
                lid_follow = rig
                    .0
                    .apply_eye_gaze(&mut s.pose, eye_look.x, eye_look.y, 0.0);
            }
            rig.0.apply_twist_bones(&mut s.pose);
        } else if near && eye_look != Vec2::ZERO {
            // With no measured skeleton the eyes are turned by their names.
            let eyes = memory
                .stand
                .get_or_insert_with(|| stand_of(&ch, &bones))
                .eyes;
            let over = Quat::from_rotation_y(eye_look.x.clamp(-0.55, 0.55))
                * Quat::from_rotation_x(eye_look.y.clamp(-0.40, 0.40));
            for eye in eyes {
                turn(&mut s.pose, eye, over);
            }
        }

        let mut head_turn = root.map_or(Quat::IDENTITY, |root| root.rotation);
        // A pose moves the pelvis in character space and a bone is moved in its parent's
        // frame: the same on a skeleton whose root rests unturned, and not on one made
        // with another axis up.
        let pelvis_frame = rig.map_or(Quat::IDENTITY, |rig| rig.0.pelvis_frame());
        for &bone_ent in ch.bone_entities.values() {
            let Ok((rest, mut tf)) = bones.get_mut(bone_ent) else {
                continue;
            };
            let rot = s
                .pose
                .rotations
                .get(rest.index)
                .copied()
                .unwrap_or(Quat::IDENTITY);
            let offset = if rest.name == "pelvis" {
                pelvis_frame * s.pose.pelvis_offset
            } else {
                Vec3::ZERO
            };
            // A look is turned as a person upright stands: left about the vertical, down
            // about the axis through the ears. A bone is turned in its parent's frame,
            // which is that on a skeleton whose bones rest unturned and is not on one
            // made with other axes, so the turn is taken into the frame the parent rests
            // in.
            let share = match rest.name {
                "neck_01" => 0.4,
                "head" => 0.6,
                _ => 0.0,
            };
            let look = if near && share > 0.0 && head_look != Vec2::ZERO {
                let turn = Quat::from_rotation_y(head_look.x * share)
                    * Quat::from_rotation_x(head_look.y * share);
                let frame = rig
                    .and_then(|rig| Some(rig.0.bind_world_rotation(rig.0.parent(rest.index)?)))
                    .unwrap_or(Quat::IDENTITY);
                frame.inverse() * turn * frame
            } else {
                Quat::IDENTITY
            };
            let translation = rest.translation + offset;
            let rotation = (look * rest.rotation * rot).normalize();
            if memory.has_locks && rest.name == "head" {
                head_turn *= Quat::from_rotation_y(head_look.x)
                    * rest.rotation
                    * rot
                    * rest.rotation.inverse();
            }
            if tf.translation != translation {
                tf.translation = translation;
            }
            if tf.rotation != rotation {
                tf.rotation = rotation;
            }
        }

        if !near {
            memory.locks = LockMotion::default();
            memory.swings.clear();
            continue;
        }
        let sweep = if memory.has_locks && anim.playing {
            memory.locks.advance(head_turn, step)
        } else {
            memory.locks = LockMotion::default();
            0.
        };
        // What hangs loose is left behind by the bone it hangs from, as that bone stood
        // when the last frame was drawn. It asks nothing of the clip or its clock: a
        // person held in one frame of a take has bones that stand still, and what hangs
        // from them comes to rest.
        s.swayed.clear();
        if let Some(sways) = sways {
            memory.swings.resize(sways.0.len(), sway::Swing::default());
            for (sway, swing) in sways.0.iter().zip(&mut memory.swings) {
                let place = ch
                    .bone_entities
                    .get(&sway.bone)
                    .and_then(|bone| stood.get(*bone).ok());
                let left = if let Some(place) = place {
                    let (scale, turned, _) = place.to_scale_rotation_translation();
                    let left = swing.advance(place.transform_point(sway.rest), step, sway);
                    sway.bind * (turned.inverse() * left) / scale.x.max(1e-6)
                } else {
                    swing.settle();
                    Vec3::ZERO
                };
                s.swayed.push(left);
            }
        }
        // A sway's shapes are given how far it is left along their axis and their way,
        // in metres.
        let swayed = |name: &str| -> Option<f32> {
            let (sway, axis, way) = ashlar_people::cooked::sway_of_shape(name)?;
            let left = s.swayed.get(sways?.named(sway)?)?;
            Some(way.weight(left.to_array()[axis]))
        };

        // The shapes the clip moves, a crossfade taking them from the clip that is left.
        let played = |name: &str| -> f32 {
            let now = clip.and_then(|clip| clip.shape(name, t));
            match leaving {
                Some((old, at, x)) => {
                    let was = old.shape(name, at).unwrap_or(0.0);
                    was + (now.unwrap_or(0.0) - was) * x
                }
                None => now.unwrap_or(0.0),
            }
        };
        let blinks = clip.is_some_and(|clip| {
            ["eyeBlinkLeft", "eyeBlinkRight"]
                .iter()
                .any(|lid| clip.shape(lid, t).is_some())
        });

        let blink_w = if blinks {
            0.0
        } else if anim.playing {
            let period = 3.0 + entity_unit_hash(person, 1) * 1.6;
            let offset = entity_unit_hash(person, 2) * period;
            let phase = (s.blink_clock + offset) % period;
            if phase < 0.16 {
                ((phase / 0.16) * std::f32::consts::PI).sin()
            } else {
                0.0
            }
        } else {
            let phase = t.rem_euclid(3.4);
            if phase < 0.16 {
                ((phase / 0.16) * std::f32::consts::PI).sin()
            } else {
                0.0
            }
        };
        let pulse = 0.55 + 0.45 * (t * 2.2).sin();

        // Only fitted hems need the measurement. Cache it across every
        // panel of this person for this frame, after the feet have settled.
        let lap = std::cell::OnceCell::new();
        let weight = |name: &str| {
            if name.starts_with("hem")
                && let Some(rig) = rig
                && let Some(value) = lap
                    .get_or_init(|| anim::HemLift::of(&rig.0, &s.pose))
                    .weight(name)
            {
                return value;
            }
            let laid = face.map_or(0.0, |face| face.weight(name));
            let shaped = shaped_eyes.and_then(|eyes| eyes.weight(name, eye_look));
            let gaze_follow = match (shaped, name) {
                (Some(weight), _) => weight,
                (None, "eyeLookUpLeft" | "eyeLookUpRight") => lid_follow.look_up,
                (None, "eyeLookDownLeft" | "eyeLookDownRight") => lid_follow.look_down,
                // A shape that turns an eye down takes the lid down with it.
                (None, "eyeBlinkLeft" | "eyeBlinkRight") if shaped_eyes.is_none() => {
                    lid_follow.blink_follow
                }
                _ => 0.0,
            };
            (eval_preset_weight(anim.expression, name, pulse, blink_w)
                + laid
                + gaze_follow
                + played(name))
            .clamp(0.0, 1.0)
        };
        let blink_l = weight("eyeBlinkLeft");
        let blink_r = weight("eyeBlinkRight");

        // A weight is written only when it moves, so a face held still uploads nothing.
        if let Ok(mut mmw) = mesh_morphs.get_mut(ch.body_entity)
            && let MeshMorphWeights::Value { weights } = mmw.bypass_change_detection()
        {
            let mut changed = false;
            for (i, w) in weights.iter_mut().enumerate() {
                let name = ch.morph_names.get(i).map_or("", String::as_str);
                let next = swayed(name).unwrap_or_else(|| weight(name));
                if (*w - next).abs() > 1e-5 {
                    *w = next;
                    changed = true;
                }
            }
            if changed {
                mmw.set_changed();
            }
        }

        // The teeth and the tongue drop with the jaw the skin's shapes open.
        for (part, names) in &ch.shaped_parts {
            if let Ok(mut mmw) = mesh_morphs.get_mut(*part)
                && let MeshMorphWeights::Value { weights } = mmw.bypass_change_detection()
            {
                let mut changed = false;
                for (w, name) in weights.iter_mut().zip(names) {
                    let next = match name.as_str() {
                        "hairSweepLeft" => sweep.max(0.),
                        "hairSweepRight" => (-sweep).max(0.),
                        name => swayed(name).unwrap_or_else(|| weight(name)),
                    };
                    if (*w - next).abs() > 1e-5 {
                        *w = next;
                        changed = true;
                    }
                }
                if changed {
                    mmw.set_changed();
                }
            }
        }

        // The lashes close with the lids.
        if let Some(lash_ent) = ch.eyelash_entity
            && let Ok(mut mmw) = mesh_morphs.get_mut(lash_ent)
            && let MeshMorphWeights::Value { weights } = mmw.bypass_change_detection()
            && weights.len() >= 2
            && ((weights[0] - blink_l).abs() > 1e-5 || (weights[1] - blink_r).abs() > 1e-5)
        {
            weights[0] = blink_l;
            weights[1] = blink_r;
            mmw.set_changed();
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

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    #[test]
    fn loose_hair_trails_a_turn_and_a_still_has_no_residual_motion() {
        let mut world = World::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_secs_f32(1. / 60.));
        world.insert_resource(time);
        let hair = world
            .spawn(MeshMorphWeights::Value {
                weights: vec![0.; 2],
            })
            .id();
        let face = world.spawn_empty().id();
        let person = world
            .spawn((
                AshlarPerson {
                    bone_entities: BTreeMap::new(),
                    socket_entities: BTreeMap::new(),
                    body_entity: face,
                    eyelash_entity: None,
                    morph_names: vec![],
                    shaped_parts: vec![(
                        hair,
                        vec!["hairSweepLeft".into(), "hairSweepRight".into()],
                    )],
                },
                PersonAnimation {
                    playing: true,
                    ..default()
                },
                Transform::IDENTITY,
            ))
            .id();
        let read = |world: &World| {
            let MeshMorphWeights::Value { weights } =
                world.get::<MeshMorphWeights>(hair).expect("hair")
            else {
                panic!("weights by value")
            };
            [weights[0], weights[1]]
        };
        let mut schedule = Schedule::default();
        schedule.add_systems(animate_people::<LevelGround>);
        schedule.run(&mut world);
        assert_eq!(read(&world), [0., 0.]);
        world.get_mut::<Transform>(person).expect("root").rotation = Quat::from_rotation_y(0.13);
        schedule.run(&mut world);
        let [left, right] = read(&world);
        assert!(left > 0. && right.abs() < f32::EPSILON);
        world
            .get_mut::<PersonAnimation>(person)
            .expect("anim")
            .playing = false;
        schedule.run(&mut world);
        assert_eq!(read(&world), [0., 0.]);
    }

    #[test]
    fn skin_and_eyes_mark_themselves_with_the_paints_face_mark() {
        let text = include_str!("face_prepass.wesl");
        assert!(text.contains("const FACE_MARK: f32 = 2.0 / 3.0;"));
        assert!((ashlar_bevy::paint::FACE_MARK - 2.0 / 3.0).abs() < f32::EPSILON);
        for shader in [
            SkinExtension::prepass_fragment_shader(),
            EyeExtension::prepass_fragment_shader(),
        ] {
            assert!(
                matches!(shader, ShaderRef::Path(ref path) if path.to_string() == FACE_PREPASS),
                "skin and eyes are drawn in the face prepass"
            );
        }
    }

    #[test]
    fn a_face_laid_over_the_preset_moves_the_shapes_it_names_and_no_others() {
        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        let face = world
            .spawn(MeshMorphWeights::Value {
                weights: vec![0.0; 3],
            })
            .id();
        let teeth = world
            .spawn(MeshMorphWeights::Value {
                weights: vec![0.0; 2],
            })
            .id();
        world.spawn((
            AshlarPerson {
                bone_entities: BTreeMap::new(),
                socket_entities: BTreeMap::new(),
                body_entity: face,
                eyelash_entity: None,
                morph_names: vec![
                    "eyeBlinkLeft".into(),
                    "jawOpen".into(),
                    "browInnerUp".into(),
                ],
                shaped_parts: vec![(teeth, vec!["jawOpen".into(), "tongueOut".into()])],
            },
            PersonAnimation {
                playing: false,
                time: 1.0,
                ..default()
            },
            PersonFace(vec![
                ("jawOpen".into(), 0.4),
                ("jawOpen".into(), 0.2),
                ("eyeBlinkLeft".into(), 1.5),
                ("mouthSmileLeft".into(), 1.0),
            ]),
        ));
        world
            .run_system_once(animate_people::<LevelGround>)
            .expect("the system runs");
        let MeshMorphWeights::Value { weights } =
            world.get::<MeshMorphWeights>(face).expect("weights")
        else {
            panic!("weights by value");
        };
        assert!((weights[0] - 1.0).abs() < 1e-6, "held to one");
        assert!(
            (weights[1] - 0.6).abs() < 1e-6,
            "two weights on one shape add"
        );
        assert!(
            weights[2].abs() < 1e-6,
            "a shape it does not name is the preset's"
        );
        let MeshMorphWeights::Value { weights } =
            world.get::<MeshMorphWeights>(teeth).expect("weights")
        else {
            panic!("weights by value");
        };
        assert!(
            (weights[0] - 0.6).abs() < 1e-6 && weights[1].abs() < 1e-6,
            "the teeth's jaw opens with the skin's, and nothing else moves them: {weights:?}"
        );
    }

    #[test]
    fn a_clip_that_moves_the_face_moves_it_and_keeps_its_own_blinks() {
        use ashlar_people::cooked::{CookedClip, CookedShapeTrack};

        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        let face = world
            .spawn(MeshMorphWeights::Value {
                weights: vec![0.0; 3],
            })
            .id();
        let poses = 4;
        let clips = anim::MotionBank::from_cooked_clips(&[CookedClip {
            name: "smile".into(),
            duration: 0.1,
            speed: 0.0,
            looped: false,
            bones: 1,
            rotations: vec![[0.0, 0.0, 0.0, 1.0]; poses],
            pelvis_offsets: vec![[0.0; 3]; poses],
            travel: Vec::new(),
            contacts: Vec::new(),
            shapes: vec![
                CookedShapeTrack {
                    name: "mouthSmileLeft".into(),
                    weights: vec![0.0, 0.2, 0.4, 0.6],
                },
                CookedShapeTrack {
                    name: "eyeBlinkLeft".into(),
                    weights: vec![0.2; poses],
                },
            ],
        }]);
        world.spawn((
            AshlarPerson {
                bone_entities: BTreeMap::new(),
                socket_entities: BTreeMap::new(),
                body_entity: face,
                eyelash_entity: None,
                morph_names: vec![
                    "eyeBlinkLeft".into(),
                    "mouthSmileLeft".into(),
                    "eyeBlinkRight".into(),
                ],
                shaped_parts: Vec::new(),
            },
            PersonClips(Arc::new(clips)),
            // Held half way between the clip's third pose and its fourth, at a time the
            // clock of a still has the lids half shut.
            PersonAnimation {
                playing: false,
                clip: Some("smile".into()),
                time: 2.5 / anim::FRAMES_PER_SECOND,
                ..default()
            },
            PersonFace(vec![("mouthSmileLeft".into(), 0.25)]),
        ));
        world
            .run_system_once(animate_people::<LevelGround>)
            .expect("the system runs");
        let MeshMorphWeights::Value { weights } =
            world.get::<MeshMorphWeights>(face).expect("weights")
        else {
            panic!("weights by value");
        };
        assert!(
            (weights[1] - 0.75).abs() < 1e-5,
            "the clip's smile between its poses, and the face laid over it: {weights:?}"
        );
        assert!(
            (weights[0] - 0.2).abs() < 1e-5 && weights[2].abs() < 1e-5,
            "the clip has its own blinks, so the clock gives neither lid one: {weights:?}"
        );
    }

    #[test]
    fn the_eyes_go_first_to_a_look_and_rest_on_it_once_the_head_has_turned() {
        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        let bone = |world: &mut World, name: &'static str, index| {
            world
                .spawn((
                    Transform::default(),
                    BoneRestPose {
                        name,
                        translation: Vec3::ZERO,
                        rotation: Quat::IDENTITY,
                        index,
                        relaxed: Quat::IDENTITY,
                        relaxed_offset: Vec3::ZERO,
                    },
                ))
                .id()
        };
        let head = bone(&mut world, "head", 0);
        let eye = bone(&mut world, "eye_l", 1);
        let person = world
            .spawn((
                Transform::default(),
                AshlarPerson {
                    bone_entities: [("head".to_owned(), head), ("eye_l".to_owned(), eye)]
                        .into_iter()
                        .collect(),
                    socket_entities: BTreeMap::new(),
                    body_entity: Entity::PLACEHOLDER,
                    eyelash_entity: None,
                    morph_names: Vec::new(),
                    shaped_parts: Vec::new(),
                },
                PersonAnimation {
                    playing: false,
                    ..default()
                },
            ))
            .id();
        let frame = |world: &mut World| {
            world
                .resource_mut::<Time>()
                .advance_by(std::time::Duration::from_secs_f64(1.0 / 60.0));
            world
                .run_system_once(animate_people::<LevelGround>)
                .expect("the system runs");
        };
        frame(&mut world);
        let turned = |world: &World, bone| {
            world
                .get::<Transform>(bone)
                .expect("a bone")
                .rotation
                .to_euler(EulerRot::YXZ)
                .0
        };
        world
            .get_mut::<PersonAnimation>(person)
            .expect("animated")
            .look = Vec2::new(0.5, 0.0);
        frame(&mut world);
        // The eyes are most of the way there at once, and the head has only begun.
        assert!(turned(&world, eye) > 0.4, "{}", turned(&world, eye));
        assert!(turned(&world, head) < 0.1, "{}", turned(&world, head));
        for _ in 0..120 {
            frame(&mut world);
        }
        // Once the head faces it, its 0.6 of the look and the neck's 0.4, the eyes look
        // out of it at what is looked at, not past it: at one part of a face or another,
        // none of them further aside than a face is wide.
        assert!(
            (turned(&world, head) - 0.3).abs() < 1e-3,
            "{}",
            turned(&world, head)
        );
        assert!(turned(&world, eye).abs() < 0.021, "{}", turned(&world, eye));
    }

    /// A skeleton whose bones all rest turned by `along`, standing as a person here
    /// stands, and which of its bones are the neck and the head.
    fn skeleton_resting(along: Quat) -> (Vec<ashlar_people::cooked::CookedBone>, [u16; 2]) {
        use ashlar_people::{BoneRole, cooked::CookedBone};

        let mut frames = Vec::<(Quat, Vec3)>::new();
        let mut cooked = Vec::<CookedBone>::new();
        let mut bone = |name: &str, role: BoneRole, parent: Option<u16>, place: [f32; 3]| {
            let place = Vec3::from_array(place);
            let (above, from) = parent.map_or((Quat::IDENTITY, Vec3::ZERO), |parent| {
                frames[usize::from(parent)]
            });
            frames.push((along, place));
            cooked.push(CookedBone {
                name: name.to_owned(),
                parent,
                translation: (above.inverse() * (place - from)).to_array(),
                rotation: (above.inverse() * along).normalize().to_array(),
                relaxed: [0.0, 0.0, 0.0, 1.0],
                relaxed_offset: [0.0; 3],
                role: Some(role),
                twist: None,
            });
            u16::try_from(cooked.len() - 1).expect("a few bones")
        };
        let pelvis = bone("pelvis", BoneRole::Pelvis, None, [0.0, 0.95, 0.0]);
        let chest = bone(
            "spine_03",
            BoneRole::Spine(2),
            Some(pelvis),
            [0.0, 1.3, 0.0],
        );
        let neck = bone("neck_01", BoneRole::Neck(0), Some(chest), [0.0, 1.48, 0.0]);
        let head = bone("head", BoneRole::Head, Some(neck), [0.0, 1.59, 0.0]);
        for (sign, [upper, lower, hand], [thigh, calf, foot]) in [
            (
                1.0,
                [
                    BoneRole::UpperArmLeft,
                    BoneRole::LowerArmLeft,
                    BoneRole::HandLeft,
                ],
                [BoneRole::ThighLeft, BoneRole::CalfLeft, BoneRole::FootLeft],
            ),
            (
                -1.0,
                [
                    BoneRole::UpperArmRight,
                    BoneRole::LowerArmRight,
                    BoneRole::HandRight,
                ],
                [
                    BoneRole::ThighRight,
                    BoneRole::CalfRight,
                    BoneRole::FootRight,
                ],
            ),
        ] {
            let side = if sign > 0.0 { "l" } else { "r" };
            let arm = bone(
                &format!("upperarm_{side}"),
                upper,
                Some(chest),
                [0.18 * sign, 1.42, 0.0],
            );
            let fore = bone(
                &format!("lowerarm_{side}"),
                lower,
                Some(arm),
                [0.2 * sign, 1.14, 0.0],
            );
            bone(
                &format!("hand_{side}"),
                hand,
                Some(fore),
                [0.21 * sign, 0.88, 0.0],
            );
            let leg = bone(
                &format!("thigh_{side}"),
                thigh,
                Some(pelvis),
                [0.09 * sign, 0.92, 0.0],
            );
            let shin = bone(
                &format!("calf_{side}"),
                calf,
                Some(leg),
                [0.09 * sign, 0.5, 0.0],
            );
            bone(
                &format!("foot_{side}"),
                foot,
                Some(shin),
                [0.09 * sign, 0.08, 0.0],
            );
        }
        (cooked, [neck, head])
    }

    #[test]
    fn crossing_a_long_stride_never_buries_the_heel() {
        let (bones, _) = skeleton_resting(Quat::IDENTITY);
        let rig = anim::Rig::from_cooked(&bones).expect("rig");
        let side = anim::Side::Left;
        let leg = rig.leg(side);
        let angle = 0.42_f32;
        let arc = rig.bind(leg.upper).distance(rig.bind(leg.end)) * (1. - angle.cos());
        let stride = |turn| {
            let mut pose = anim::Pose::bind(&rig);
            pose.pelvis_offset.y -= arc;
            pose.set_world(&rig, leg.upper, Quat::from_rotation_x(turn));
            pose.set_world(&rig, leg.end, Quat::IDENTITY);
            pose
        };
        let (from, to) = (stride(angle), stride(-angle));
        let mut half = from.blend(&to, 0.5);
        let heel = |p: &anim::Pose| p.position(&rig, leg.end).y;
        let low = heel(&from).min(heel(&to));
        assert!(heel(&half) < low - 0.05);
        clear_floor(&rig, &from, &to, &mut half);
        assert!((heel(&half) - low).abs() < 0.001);
        assert!(half.world(&rig, leg.end).angle_between(Quat::IDENTITY) < 0.001);
        let mut raised = to.clone();
        raised.pelvis_offset.y += 0.3;
        let before = heel(&raised);
        clear_floor(&rig, &from, &to, &mut raised);
        assert_eq!(heel(&raised), before);
    }

    #[test]
    fn a_head_on_bones_made_with_other_axes_turns_about_the_vertical_to_a_look() {
        // Bones that rest with their length along their own `x`, as many made elsewhere
        // do.
        let along = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)
            * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let (cooked, [neck, head]) = skeleton_resting(along);
        let rig = anim::Rig::from_cooked(&cooked).expect("a whole skeleton");

        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        let joint = |world: &mut World, name: &'static str, index: u16| {
            let rest = &cooked[usize::from(index)];
            world
                .spawn((
                    Transform::default(),
                    BoneRestPose {
                        name,
                        translation: Vec3::from_array(rest.translation),
                        rotation: Quat::from_array(rest.rotation),
                        index: usize::from(index),
                        relaxed: Quat::IDENTITY,
                        relaxed_offset: Vec3::ZERO,
                    },
                ))
                .id()
        };
        let (neck_bone, head_bone) = (
            joint(&mut world, "neck_01", neck),
            joint(&mut world, "head", head),
        );
        let person = world
            .spawn((
                Transform::default(),
                AshlarPerson {
                    bone_entities: [
                        ("neck_01".to_owned(), neck_bone),
                        ("head".to_owned(), head_bone),
                    ]
                    .into_iter()
                    .collect(),
                    socket_entities: BTreeMap::new(),
                    body_entity: Entity::PLACEHOLDER,
                    eyelash_entity: None,
                    morph_names: Vec::new(),
                    shaped_parts: Vec::new(),
                },
                PersonAnimation {
                    playing: false,
                    ..default()
                },
                PersonRig(rig),
            ))
            .id();
        world
            .get_mut::<PersonAnimation>(person)
            .expect("animated")
            .look = Vec2::new(0.5, 0.2);
        for _ in 0..180 {
            world
                .resource_mut::<Time>()
                .advance_by(std::time::Duration::from_secs_f64(1.0 / 60.0));
            world
                .run_system_once(animate_people::<LevelGround>)
                .expect("the system runs");
        }
        // The head as it stands in the person's own space: the chest at rest, and the
        // neck and the head as they were turned.
        let turned = |world: &World, bone| world.get::<Transform>(bone).expect("a bone").rotation;
        let stands = along * turned(&world, neck_bone) * turned(&world, head_bone);
        let asked = Quat::from_rotation_y(0.5) * Quat::from_rotation_x(0.2);
        // The neck takes two fifths and the head the rest, each left and then down, so
        // the whole is near the look and not exactly it.
        let faces = stands * along.inverse() * Vec3::Z;
        let wanted = asked * Vec3::Z;
        assert!(
            faces.angle_between(wanted) < 0.03,
            "it faces {faces}, for {wanted}"
        );
        let ears = stands * along.inverse() * Vec3::X;
        assert!(
            ears.y.abs() < 0.04,
            "one ear is {} over the other: a look is no tilt of the head",
            ears.y
        );
    }

    /// A person with a neck and a head, in a clip whose poses stand with the trunk
    /// turned by each of `stances` to their left, a thirtieth of a second apart. They
    /// are asked to look by `look` and held at each of `steps` in turn, a pose of the
    /// clip for a number of frames. Gives where their face points in their own space at
    /// the end.
    fn faces_after(stances: &[f32], steps: &[(usize, u32)], look: Vec2, over_clip: f32) -> Vec3 {
        use ashlar_people::cooked::CookedClip;

        let along = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)
            * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let (cooked, [neck, head]) = skeleton_resting(along);
        let rig = anim::Rig::from_cooked(&cooked).expect("a whole skeleton");
        let rotations = stances
            .iter()
            .flat_map(|aside| {
                let mut stance = anim::Pose::bind(&rig);
                stance.set_world(&rig, rig.pelvis, Quat::from_rotation_y(*aside));
                stance.rotations
            })
            .map(|turn| turn.to_array())
            .collect();
        let clips = anim::MotionBank::from_cooked_clips(&[CookedClip {
            name: "bladed".into(),
            duration: 1.0,
            speed: 0.0,
            looped: true,
            bones: u16::try_from(cooked.len()).expect("a few bones"),
            rotations,
            pelvis_offsets: vec![[0.0; 3]; stances.len()],
            travel: Vec::new(),
            contacts: Vec::new(),
            shapes: Vec::new(),
        }]);

        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        let joint = |world: &mut World, name: &'static str, index: u16| {
            let rest = &cooked[usize::from(index)];
            world
                .spawn((
                    Transform::default(),
                    BoneRestPose {
                        name,
                        translation: Vec3::from_array(rest.translation),
                        rotation: Quat::from_array(rest.rotation),
                        index: usize::from(index),
                        relaxed: Quat::IDENTITY,
                        relaxed_offset: Vec3::ZERO,
                    },
                ))
                .id()
        };
        let (neck_bone, head_bone) = (
            joint(&mut world, "neck_01", neck),
            joint(&mut world, "head", head),
        );
        let person = world
            .spawn((
                Transform::default(),
                AshlarPerson {
                    bone_entities: [
                        ("neck_01".to_owned(), neck_bone),
                        ("head".to_owned(), head_bone),
                    ]
                    .into_iter()
                    .collect(),
                    socket_entities: BTreeMap::new(),
                    body_entity: Entity::PLACEHOLDER,
                    eyelash_entity: None,
                    morph_names: Vec::new(),
                    shaped_parts: Vec::new(),
                },
                PersonClips(Arc::new(clips)),
                PersonAnimation {
                    playing: false,
                    clip: Some("bladed".into()),
                    look,
                    look_over_clip: over_clip,
                    ..default()
                },
                PersonRig(rig),
            ))
            .id();
        let mut aside = 0.0;
        for &(pose, frames) in steps {
            aside = stances[pose];
            world
                .get_mut::<PersonAnimation>(person)
                .expect("the person")
                .time = pose as f32 / anim::FRAMES_PER_SECOND;
            for _ in 0..frames {
                world
                    .resource_mut::<Time>()
                    .advance_by(std::time::Duration::from_secs_f64(1.0 / 60.0));
                world
                    .run_system_once(animate_people::<LevelGround>)
                    .expect("the system runs");
            }
        }
        // The chest stands as the clip turned it, and the neck and the head as they were
        // turned on it.
        let turned = |world: &World, bone| world.get::<Transform>(bone).expect("a bone").rotation;
        let stands = Quat::from_rotation_y(aside)
            * along
            * turned(&world, neck_bone)
            * turned(&world, head_bone);
        stands * along.inverse() * Vec3::Z
    }

    /// The same person held three seconds in a stance with the trunk turned `aside`.
    fn faces_from_a_stance_turned(aside: f32, look: Vec2, over_clip: f32) -> Vec3 {
        faces_after(&[aside, aside], &[(0, 180)], look, over_clip)
    }

    /// How far to the person's left a direction in their own space points, radians.
    fn aside_of(faces: Vec3) -> f32 {
        faces.x.atan2(faces.z)
    }

    #[test]
    fn a_look_over_the_clip_brings_the_face_round_from_a_stance_turned_aside() {
        // A stance with the trunk 0.4 rad to the person's right, as one who stands
        // guard has it, and somebody to look at 0.2 rad to their left.
        let look = Vec2::new(0.2, 0.0);
        let wanted = Quat::from_rotation_y(0.2) * Vec3::Z;

        let offset = faces_from_a_stance_turned(-0.4, look, 0.0);
        assert!(
            (aside_of(offset) + 0.2).abs() < 0.03,
            "a look that is an offset is added to the clip's turn, and looks past: {offset}"
        );
        let over = faces_from_a_stance_turned(-0.4, look, 1.0);
        assert!(
            over.angle_between(wanted) < 0.03,
            "a look over the clip faces {over}, for {wanted}"
        );
        // Half over the clip takes half of the clip's turn off.
        let half = faces_from_a_stance_turned(-0.4, look, 0.5);
        assert!(
            aside_of(half).abs() < 0.03,
            "half over the clip faces {half}"
        );
        // A stance that is not turned is looked from as it was.
        let straight = faces_from_a_stance_turned(0.0, look, 1.0);
        assert!(
            straight.angle_between(wanted) < 0.03,
            "from a stance that faces ahead: {straight}"
        );
    }

    #[test]
    fn a_look_over_the_clip_leaves_the_clip_a_quick_turn_of_the_head() {
        // Somebody who stands square and looks ahead, and a blow that swings them
        // 0.5 rad aside. A tenth of a second in, the head has gone with the swing.
        let swung = faces_after(&[0.0, 0.5], &[(0, 120), (1, 6)], Vec2::ZERO, 1.0);
        assert!(
            aside_of(swung) > 0.4,
            "a head that answered the swing would trail it: {swung}"
        );
        // Back from it, the head is where it was, and has not swung the other way.
        let back = faces_after(&[0.0, 0.5], &[(0, 120), (1, 6), (0, 1)], Vec2::ZERO, 1.0);
        assert!(aside_of(back).abs() < 0.1, "after the swing: {back}");
        // Held there four seconds the turn is a stance, and the face comes back round.
        let held = faces_after(&[0.0, 0.5], &[(0, 120), (1, 240)], Vec2::ZERO, 1.0);
        assert!(aside_of(held).abs() < 0.03, "a turn that is held: {held}");
    }

    #[test]
    fn a_look_over_the_clip_leaves_a_pose_no_neck_answers() {
        // Turned 2.5 rad from ahead, as somebody is halfway through a roll. The look is
        // the offset from the clip it would be at 0, and the head is not wrung round.
        let look = Vec2::new(0.2, 0.0);
        let away = faces_from_a_stance_turned(2.5, look, 1.0);
        let offset = faces_from_a_stance_turned(2.5, look, 0.0);
        assert!(
            away.angle_between(offset) < 0.03,
            "over the clip {away}, as an offset {offset}"
        );
        // A turn a neck does answer is answered in full.
        let near = faces_from_a_stance_turned(0.8, look, 1.0);
        assert!((aside_of(near) - 0.2).abs() < 0.03, "0.8 rad aside: {near}");
    }

    #[test]
    fn thin_shadows_marks_garments_added_after_spawn() {
        let mut world = World::new();
        let root = world.spawn(ThinShadows).id();
        let buckle = world
            .spawn((Name::new("belt_buckle"), Mesh3d::default()))
            .id();
        let coat = world
            .spawn((Name::new("coat_shell"), Mesh3d::default()))
            .id();
        world.entity_mut(root).add_children(&[buckle, coat]);
        world.run_system_once(thin_shadows).expect("runs");
        assert!(world.entity(buckle).contains::<NotShadowCaster>());
        assert!(!world.entity(coat).contains::<NotShadowCaster>());
    }
}
