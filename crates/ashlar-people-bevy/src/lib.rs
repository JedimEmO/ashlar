//! The Bevy adapter for ashlar's people: what a game links to draw, dress and animate them.
//!
//! - [`SkinMaterial`] (`skin_sss.wesl`): single-pass PBR + pre-integrated subsurface wrap scatter,
//!   dual-lobe specular and close-up pores.
//! - [`HairMaterial`] (`hair_kajiya.wesl` + `hair_prepass.wesl`): anisotropic strand highlight,
//!   darker roots, NaN-safe hashed alpha cutout, and LOD dithering.
//! - [`EyeMaterial`] (`eye_wet.wesl`): corneal refraction parallax under a wet clearcoat with
//!   outdoor + indoor catchlights.
//! - [`ClothMaterial`] (`cloth_sheen.wesl`): grazing fibre sheen for garments.
//! - Unified with `ashlar-bevy`'s [`AshlarInteriorLight`] (zero per-frame full-store scans)
//!   and compressed `Arc`-shared [`MotionBank`](anim::MotionBank) clips (zero spawn/frame mallocs).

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
mod indoor;
pub mod levels;
pub mod presence;
#[cfg(feature = "preview")]
pub mod preview;
mod skins;

use std::collections::BTreeMap;
use std::sync::Arc;

/// Unified room bounce lighting resource from `ashlar-bevy`.
pub use ashlar_bevy::prelude::AshlarInteriorLight;
/// Where on a person a thing is held or hung: a hand's grip, a hip, the back.
pub use ashlar_people::SocketId;
/// Rigs, poses and clips, for a game that plays them on a spawned person.
pub use ashlar_people_anim as anim;
use bevy::{
    asset::embedded_asset,
    ecs::entity::EntityHashMap,
    light::NotShadowCaster,
    mesh::morph::MeshMorphWeights,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::ShaderRef,
};
pub use cooked::{
    BodyAsset, BodyFeet, BodyLoader, GarmentAsset, GarmentLoader, HeadAsset, HeadLoader,
    MotionBankAsset, MotionBankLoader, PeopleStores, PersonAsset, PersonLoadError, PersonLoader,
    clip_of, cooked_clip, standard_of,
};
pub use distant::DistantMaterial;
pub use dress::{
    CloseUp, DressPlugin, Dressing, Outfit, PersonBody, PersonFailed, PersonFile, PersonHead,
    PersonMotionBank, PersonPart, PersonSpawned,
};
pub use drive::{Claim, Claims, DrivePeople, DrivePlugin, LookAt, Motion, PersonDrive, head_turn};
pub use levels::{
    LevelDistances, LevelPeople, LevelsPlugin, PartLevels, PeopleLevels, PeopleView, PersonLevel,
    PersonLevelHold, Posed,
};
pub use presence::{PersonNear, PresencePeople, PresencePlugin, PresenceSettings};
#[cfg(feature = "preview")]
pub use preview::{
    AshlarPeoplePreviewPlugin, AshlarPeopleWorkshopPlugin, CUTOUT_ALPHA, CharacterClothRig,
    CharacterMaterialStores, CharacterRenderAssets, ClothWind, STUDIO_FILL_DIRECTION,
    STUDIO_KEY_DIRECTION, STUDIO_RIM_DIRECTION, SimulatedCloth, SpawnedCharacter,
    StudioEnvironmentMap, TextureWrap, attachment_mesh_to_bevy, baked_mesh_to_bevy,
    baked_mesh_to_bevy_unskinned, filtered_sampler, generate_studio_hdr_cubemap,
    material_binding_to_standard, spawn_equipped_character_styled,
};

/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our single-pass WESL skin shader.
pub type SkinMaterial = ExtendedMaterial<StandardMaterial, SkinExtension>;
/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our WESL hair shader.
pub type HairMaterial = ExtendedMaterial<StandardMaterial, HairExtension>;
/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our WESL eye shader.
pub type EyeMaterial = ExtendedMaterial<StandardMaterial, EyeExtension>;
/// Extended PBR material pairing Bevy's [`StandardMaterial`] with our WESL cloth sheen shader.
pub type ClothMaterial = ExtendedMaterial<StandardMaterial, ClothExtension>;
/// Plain person part drawn with [`AshlarInteriorLight`] room bounce.
pub type IndoorMaterial = ExtendedMaterial<StandardMaterial, IndoorExtension>;

/// Packed single-UBO uniform for [`SkinExtension`].
#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default, PartialEq)]
pub struct SkinUniform {
    /// `(melanin, scatter, vellus_sheen, pore_relief)`, each in `0..=1`.
    pub params: Vec4,
    /// Room bounce (`AshlarInteriorLight`), linear RGB in `xyz`, cd/m².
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
}

/// Packed single-UBO uniform for [`HairExtension`].
#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default, PartialEq)]
pub struct HairUniform {
    /// `(anisotropy, strand_jitter, root_darkening, back_light)`, each in `0..=1`.
    pub params: Vec4,
    /// Linear hair pigment in `rgb`; `w` is 1 for soft hashed edges, 0 for hard cutoff.
    pub tint: Vec4,
    /// Room bounce (`AshlarInteriorLight`), linear RGB in `xyz`, cd/m².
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
    /// `(refraction_depth, iris_radius_uv, unused, unused)`.
    pub params: Vec4,
    /// Room bounce (`AshlarInteriorLight`), linear RGB in `xyz`, cd/m².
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
}

/// Packed single-UBO uniform for [`ClothExtension`].
#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default, PartialEq)]
pub struct ClothUniform {
    /// `(sheen_strength, unused, unused, unused)`.
    pub params: Vec4,
    /// Room bounce (`AshlarInteriorLight`), linear RGB in `xyz`, cd/m².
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
    /// Room bounce (`AshlarInteriorLight`), linear RGB in `xyz`, cd/m².
    pub indoor: Vec4,
}

/// Extension carrying [`AshlarInteriorLight`] room bounce for plain parts (1 UBO).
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
        embedded_asset!(app, "eye_wet.wesl");
        embedded_asset!(app, "cloth_sheen.wesl");
        embedded_asset!(app, "plain_indoor.wesl");
        app.add_plugins((
            DressPlugin,
            DrivePlugin,
            LevelsPlugin,
            PresencePlugin,
            skins::FirstFrameSkinsPlugin,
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

/// Poses each spawned person from their [`PersonAnimation`] in [`AnimatePeople`].
#[derive(Default)]
pub struct AnimatePlugin;

impl Plugin for AnimatePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, animate_people.in_set(AnimatePeople));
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
    pub body_entity: Entity,
    /// Optional 3D eyelash [`Entity`] whose `eyeBlinkLeft/Right` morphs sync with the body.
    pub eyelash_entity: Option<Entity>,
    /// Ordered runtime morph target names (e.g. `ARKit` expression names).
    pub morph_names: Vec<String>,
    /// The head's other parts that carry the face's shapes (teeth, tongue, brows, beard).
    pub shaped_parts: Vec<(Entity, Vec<String>)>,
}

/// Procedural idle/breathing/blinking/clip animation component.
#[derive(Component, Debug)]
pub struct PersonAnimation {
    /// Whether animation playback is active.
    pub playing: bool,
    /// Name of the clip to play from the person's [`PersonClips`].
    pub clip: Option<String>,
    /// Accumulated animation phase in seconds.
    pub time: f32,
    /// The clip being left, while changing from one to another.
    pub leaving: Option<Leaving>,
    /// Target look angles `(yaw_left, pitch_down)` in radians.
    pub look: Vec2,
    /// Active full-face `ARKit` expression preset.
    pub expression: ExpressionPreset,
}

/// Weights of a person's face's shapes by name, laid over their [`ExpressionPreset`].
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
    /// The time into it, in seconds.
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
            expression: ExpressionPreset::NaturalBlink,
        }
    }
}

/// Rest local transform stored on every spawned bone.
#[derive(Component, Clone, Copy, Debug)]
pub struct BoneRestPose {
    /// Canonical bone name.
    pub name: &'static str,
    /// Rest translation relative to parent bone.
    pub translation: Vec3,
    /// Rest rotation relative to parent bone.
    pub rotation: Quat,
    /// Index of the bone in the person's skeleton.
    pub index: usize,
    /// The bone's rotation when the person stands at rest.
    pub relaxed: Quat,
    /// How far the bone is moved when the person stands at rest. Zero but for the pelvis.
    pub relaxed_offset: Vec3,
}

/// On a person not posed since they were spawned or last hidden.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Unposed;

/// The measured skeleton of a spawned person, on the person's root entity.
#[derive(Component, Clone, Debug)]
pub struct PersonRig(pub anim::Rig);

/// The compressed, `Arc`-shared clips a spawned person can play, on the person's root entity.
///
/// Cloning across 1,000 crowd members is a single atomic refcount bump (zero heap allocations).
#[derive(Component, Clone, Debug, Default)]
pub struct PersonClips(pub Arc<anim::MotionBank>);

impl PersonClips {
    /// Compresses a [`anim::ClipSet`] into a shared [`anim::MotionBank`].
    #[must_use]
    pub fn from_set(set: &anim::ClipSet) -> Self {
        Self(Arc::new(anim::MotionBank::from_clip_set(set)))
    }
}

/// Which feet each of a person's clips has down, and the lock that holds them.
#[derive(Component, Clone, Debug)]
pub struct PersonFeet {
    /// Each clip's feet, by clip name, shared across every person on the body.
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

    /// How far down each foot is in `clip` at `time`, or `None` for an unknown clip.
    #[must_use]
    pub fn down(&self, clip: &str, time: f32) -> Option<[f32; 2]> {
        self.contacts.get(clip).map(|contacts| contacts.at(time))
    }
}

/// On a person's root: only the body, hair volume and major garments cast shadows.
///
/// Works for both initial body/head parts AND garments or close-up heads added dynamically later.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ThinShadows;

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
    // 1. Existing descendants when `ThinShadows` is freshly added to a root.
    for person in &added_people {
        for part in children.iter_descendants(person) {
            if let Ok(name) = parts.get(part)
                && !casts_thin_shadow(name.as_str())
            {
                commands.entity(part).try_insert(NotShadowCaster);
            }
        }
    }
    // 2. Dynamically added garments / close-up heads spawned under a root that already has `ThinShadows`.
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

/// Deterministic per-entity hash in `0.0..1.0` so crowds never blink in unison.
fn entity_unit_hash(entity: Entity, salt: u32) -> f32 {
    let mut h = entity.index_u32().wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65_536.0
}

/// Scratch buffers and smoothed look states reused across frames with zero heap allocations.
#[derive(Default)]
pub(crate) struct AnimateScratch {
    pose: anim::Pose,
    old_pose: anim::Pose,
    blended_pose: anim::Pose,
    smoothed_look: EntityHashMap<Vec2>,
    blink_clock: f32,
}

/// Head gaze angular smoothing time constant, seconds (eyes lead instantly; head follows).
const HEAD_LOOK_SMOOTH: f32 = 0.14;

#[allow(
    clippy::type_complexity,
    clippy::too_many_lines,
    clippy::needless_pass_by_value,
    reason = "zero-allocation per-frame pose + eye-lead gaze + guarded morph evaluation"
)]
pub(crate) fn animate_people(
    time: Res<Time>,
    mut commands: Commands,
    mut scratch: Local<AnimateScratch>,
    mut chars: Query<
        (
            (Entity, &AshlarPerson, Option<&Transform>),
            (Option<&Visibility>, Has<Unposed>),
            &mut PersonAnimation,
            Option<&PersonClips>,
            Option<&InheritedVisibility>,
            Option<&Posed>,
            Option<&PersonLevel>,
            Option<&PersonFace>,
            (Option<&PersonRig>, Option<&mut PersonFeet>),
        ),
        Without<BoneRestPose>,
    >,
    mut bones: Query<(&BoneRestPose, &mut Transform)>,
    mut mesh_morphs: Query<&mut MeshMorphWeights>,
) {
    let dt = time.delta_secs();
    scratch.blink_clock += dt;
    let look_alpha = if dt > 0.0 {
        1.0 - (-dt / HEAD_LOOK_SMOOTH).exp()
    } else {
        1.0
    };

    for (
        (person, ch, root),
        (visibility, unposed),
        mut anim,
        clips,
        shown,
        posed,
        level,
        face,
        (rig, mut feet),
    ) in &mut chars
    {
        if anim.playing {
            anim.time += dt;
        }
        let hidden = visibility == Some(&Visibility::Hidden);
        let skipped =
            shown.is_some_and(|shown| !shown.get()) || posed.is_some_and(|posed| !posed.0);
        if hidden || (skipped && !unposed) {
            if hidden && !unposed {
                commands.entity(person).try_insert(Unposed);
            }
            if let Some(feet) = feet.as_mut() {
                feet.lock.reset();
            }
            continue;
        }
        if unposed {
            commands.entity(person).try_remove::<Unposed>();
        }

        let near = level.is_none_or(|level| *level == PersonLevel::Street);
        let t = anim.time;
        let breathe = (t * 1.35).sin();

        // Smooth head gaze while eyes lead immediately toward `anim.look`.
        let head_look = if near {
            let cur = scratch.smoothed_look.entry(person).or_insert(anim.look);
            *cur = cur.lerp(anim.look, look_alpha);
            *cur
        } else {
            Vec2::ZERO
        };
        // Residual gaze delta + 35% of total look goes to eyeballs so eyes lead the head turn!
        let eye_look = if near {
            (anim.look - head_look) + head_look * 0.35
        } else {
            Vec2::ZERO
        };

        let clip = anim
            .clip
            .as_deref()
            .and_then(|name| clips.and_then(|clips| clips.0.get(name)));
        let leaving = anim.leaving.as_ref().and_then(|leaving| {
            let old = clips?.0.get(&leaving.clip)?;
            let x = leaving.progress.clamp(0.0, 1.0);
            Some((old, leaving.time, x * x * (3.0 - 2.0 * x)))
        });

        let s = &mut *scratch;
        let has_pose = if let Some(clip) = clip {
            clip.sample_into(t, &mut s.pose);
            if let Some((old, at, x)) = leaving {
                old.sample_into(at, &mut s.old_pose);
                s.old_pose.blend_into(&s.pose, x, &mut s.blended_pose);
                s.pose.copy_from(&s.blended_pose);
            }
            true
        } else {
            false
        };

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

        let mut lid_follow = anim::EyeLidFollow::default();
        if has_pose {
            match (rig.zip(root), feet.as_mut(), down) {
                (Some((rig, root)), Some(feet), Some(down)) if near => {
                    let yaw = root.rotation.to_euler(EulerRot::YXZ).0;
                    feet.lock
                        .hold(&rig.0, &mut scratch.pose, (root.translation, yaw), down, dt);
                }
                (_, Some(feet), _) => feet.lock.reset(),
                _ => {}
            }
            if let Some(rig) = rig {
                if near && eye_look.length_squared() > 1e-6 {
                    lid_follow =
                        rig.0
                            .apply_eye_gaze(&mut scratch.pose, eye_look.x, eye_look.y, 0.0);
                }
                rig.0.apply_twist_bones(&mut scratch.pose);
            }
        } else if let Some(feet) = feet.as_mut() {
            feet.lock.reset();
        }

        for &bone_ent in ch.bone_entities.values() {
            let Ok((rest, mut tf)) = bones.get_mut(bone_ent) else {
                continue;
            };
            let (rot, offset) = if has_pose {
                (
                    scratch
                        .pose
                        .rotations
                        .get(rest.index)
                        .copied()
                        .unwrap_or(Quat::IDENTITY),
                    if rest.name == "pelvis" {
                        scratch.pose.pelvis_offset
                    } else {
                        Vec3::ZERO
                    },
                )
            } else {
                let over = match rest.name {
                    "spine_01" => Quat::from_rotation_x(0.014 * breathe),
                    "spine_03" => Quat::from_rotation_x(0.018 * breathe),
                    "neck_01" => Quat::from_rotation_y(0.05 * (t * 0.55).sin()),
                    "head" => {
                        let micro_saccade = ((t * 2.7).sin() * (t * 1.13).cos()).powi(3) * 0.025;
                        Quat::from_rotation_y(0.09 * (t * 0.55).sin() + micro_saccade)
                            * Quat::from_rotation_x(0.025 * (t * 0.85).cos())
                    }
                    "eye_l" | "eye_r" if near && eye_look.length_squared() > 1e-6 => {
                        Quat::from_rotation_y(eye_look.x.clamp(-0.55, 0.55))
                            * Quat::from_rotation_x(eye_look.y.clamp(-0.40, 0.40))
                    }
                    _ => Quat::IDENTITY,
                };
                (rest.relaxed * over, rest.relaxed_offset)
            };
            let share = match rest.name {
                "neck_01" => 0.4,
                "head" => 0.6,
                _ => 0.0,
            };
            let look = if near && share > 0.0 && head_look.length_squared() > 1e-8 {
                Quat::from_rotation_y(head_look.x * share)
                    * Quat::from_rotation_x(head_look.y * share)
            } else {
                Quat::IDENTITY
            };
            let next_translation = rest.translation + offset;
            let next_rotation = (look * rest.rotation * rot).normalize();
            // Guard Transform writes so stationary bones don't trigger change detection / skin re-uploads.
            if tf.translation.distance_squared(next_translation) > 1e-10 {
                tf.translation = next_translation;
            }
            if tf.rotation.dot(next_rotation).abs() < 0.999_999 {
                tf.rotation = next_rotation;
            }
        }

        if !near {
            continue;
        }

        // Per-entity desynchronized blink clock (period 3.0..4.6s, unique phase per entity)
        // when playing, or deterministic at explicit `anim.time` when paused (for tests/captures).
        let blink_w = if anim.playing {
            let period = 3.0 + entity_unit_hash(person, 1) * 1.6;
            let offset = entity_unit_hash(person, 2) * period;
            let phase = (scratch.blink_clock + offset) % period;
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

        let weight = |name: &str| {
            let laid = face.map_or(0.0, |face| face.weight(name));
            let gaze_follow = match name {
                "eyeLookUpLeft" | "eyeLookUpRight" => lid_follow.look_up,
                "eyeLookDownLeft" | "eyeLookDownRight" => lid_follow.look_down,
                "eyeBlinkLeft" | "eyeBlinkRight" => lid_follow.blink_follow,
                _ => 0.0,
            };
            (eval_preset_weight(anim.expression, name, pulse, blink_w) + laid + gaze_follow)
                .clamp(0.0, 1.0)
        };
        let blink_l = weight("eyeBlinkLeft");
        let blink_r = weight("eyeBlinkRight");

        // Guard MeshMorphWeights writes so unchanged expressions don't trigger GPU buffer re-upload!
        if let Ok(mut mmw) = mesh_morphs.get_mut(ch.body_entity)
            && let MeshMorphWeights::Value { weights } = mmw.bypass_change_detection()
        {
            let mut changed = false;
            for (i, w) in weights.iter_mut().enumerate() {
                let name = ch.morph_names.get(i).map_or("", String::as_str);
                let next = weight(name);
                if (*w - next).abs() > 1e-5 {
                    *w = next;
                    changed = true;
                }
            }
            if changed {
                mmw.set_changed();
            }
        }

        for (part, names) in &ch.shaped_parts {
            if let Ok(mut mmw) = mesh_morphs.get_mut(*part)
                && let MeshMorphWeights::Value { weights } = mmw.bypass_change_detection()
            {
                let mut changed = false;
                for (w, name) in weights.iter_mut().zip(names) {
                    let next = weight(name);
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
            .run_system_once(animate_people)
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
