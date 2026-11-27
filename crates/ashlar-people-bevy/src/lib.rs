//! The Bevy adapter for ashlar's people: what a game links to draw, dress and animate them.
//!
//! A person reaches a game as cooked files: a `.person` recipe naming a `.body`, a
//! `.head` and the `.garment` files they wear. Put a [`PersonFile`] on an entity and
//! [`AshlarPeoplePlugin`] spawns the person under it when the files have loaded: a
//! skeleton, skinned parts, and four materials over Bevy's standard one. What they wear is
//! their [`Outfit`], which a game can change at any time; the [`dress`] module has how.
//! People on one body share its meshes, maps and materials, each with a head of their
//! own, and a garment worn by several is held once.
//!
//! - [`SkinMaterial`] (`skin_sss.wesl`): per-channel soft diffuse, shadowed back-lighting,
//!   a two-lobe specular and close-up pores.
//! - [`HairMaterial`] (`hair_kajiya.wesl`): anisotropic strand highlight, darker roots and
//!   cut-out cards.
//! - [`EyeMaterial`] (`eye_wet.wesl`): corneal refraction parallax under a wet clearcoat.
//! - [`ClothMaterial`] (`cloth_sheen.wesl`): grazing fibre sheen for garments.
//!
//! Every material is lit by Bevy's own PBR lighting, so a person answers to any light,
//! shadow, environment map and exposure the scene uses.
//!
//! [`PersonAnimation`] names the clip a person is in and the time into it. The crate
//! that makes people, `ashlar-people-bake`, is not a dependency of this one.
//!
//! What a person does is somebody else's to decide. A driver writes a [`PersonDrive`]
//! on the person's root each frame, and [`DrivePlugin`] puts them there and in that
//! clip; [`Claims`] says which driver has them. The [`drive`] module has the whole of it.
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
mod indoor;
pub mod levels;
pub mod presence;
mod skins;

use std::collections::BTreeMap;

/// Where on a person a thing is held or hung: a hand's grip, a hip, the back.
pub use ashlar_people::SocketId;
/// Rigs, poses and clips, for a game that plays them on a spawned person.
pub use ashlar_people_anim as anim;
use bevy::{
    asset::embedded_asset,
    light::NotShadowCaster,
    mesh::morph::MeshMorphWeights,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};
pub use cooked::{
    BodyAsset, BodyFeet, BodyLoader, GarmentAsset, GarmentLoader, HeadAsset, HeadLoader,
    PeopleStores, PersonAsset, PersonLoadError, PersonLoader, clip_of, cooked_clip, standard_of,
};
pub use distant::DistantMaterial;
pub use dress::{
    CloseUp, DressPlugin, Dressing, Outfit, PersonBody, PersonFailed, PersonFile, PersonHead,
    PersonPart, PersonSpawned,
};
pub use drive::{Claim, Claims, DrivePeople, DrivePlugin, LookAt, Motion, PersonDrive, head_turn};
pub use indoor::PeopleIndoorLight;
pub use levels::{
    LevelDistances, LevelPeople, LevelsPlugin, PartLevels, PeopleLevels, PeopleView, PersonLevel,
    Posed,
};
pub use presence::{PersonNear, PresencePeople, PresencePlugin, PresenceSettings};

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
    /// The light that has gone round the room the person stands in, linear RGB in
    /// `xyz`, cd/m²: [`PeopleIndoorLight`] writes it. Zero adds nothing.
    #[uniform(110)]
    pub indoor: Vec4,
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
    /// The light that has gone round the room the person stands in, linear RGB in
    /// `xyz`, cd/m²: [`PeopleIndoorLight`] writes it. Zero adds nothing.
    #[uniform(110)]
    pub indoor: Vec4,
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
    /// The light that has gone round the room the person stands in, linear RGB in
    /// `xyz`, cd/m²: [`PeopleIndoorLight`] writes it. Zero adds nothing.
    #[uniform(110)]
    pub indoor: Vec4,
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
    /// The light that has gone round the room the person stands in, linear RGB in
    /// `xyz`, cd/m²: [`PeopleIndoorLight`] writes it. Zero adds nothing.
    #[uniform(110)]
    pub indoor: Vec4,
}

impl MaterialExtension for ClothExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/cloth_sheen.wesl".into()
    }
}

/// A person's plain part, a buckle or a boot, or a far person's merged mesh, drawn as
/// the standard material draws it, with [`PeopleIndoorLight`] on it: what such a part is
/// drawn in while that resource is there.
pub type IndoorMaterial = ExtendedMaterial<StandardMaterial, IndoorExtension>;

/// The [`IndoorMaterial`]'s extension: the room's light, and nothing else.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct IndoorExtension {
    /// The light that has gone round the room, linear RGB in `xyz`, cd/m².
    #[uniform(110)]
    pub indoor: Vec4,
}

impl MaterialExtension for IndoorExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://ashlar_people_bevy/plain_indoor.wesl".into()
    }
}

/// The systems that pose people, in `Update`. Order a system after it to read the pose.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AnimatePeople;

/// Registers the people's materials and shaders, the loaders of `.person`, `.body`,
/// `.head` and `.garment` files, and the systems that spawn a loaded person, dress them,
/// apply their [`PersonDrive`], give them their level of detail, spawn and take away the
/// ones [`PersonNear`], and pose them.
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
        .add_systems(Update, thin_shadows);
    }
}

/// Poses each spawned person from their [`PersonAnimation`] in [`AnimatePeople`]:
/// their clip and the one they are leaving, their feet held to the ground, their look,
/// their blinks and their face. [`AshlarPeoplePlugin`] adds it; a test or a tool without
/// a renderer can add it alone.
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
    /// On a person spawned with no head it is the root, which has none.
    pub body_entity: Entity,
    /// Optional 3D eyelash [`Entity`] whose `eyeBlinkLeft/Right` morphs sync with the body.
    pub eyelash_entity: Option<Entity>,
    /// Ordered runtime morph target names (e.g. `ARKit` expression names).
    pub morph_names: Vec<String>,
    /// The head's other parts that carry the face's shapes, each with the names of its
    /// shapes in order: the lower teeth and the tongue, which drop with `jawOpen`. Each
    /// shape is given the weight the skin's of the same name has.
    pub shaped_parts: Vec<(Entity, Vec<String>)>,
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
    /// How far the head is turned from where the clip has it, to look at something:
    /// to the person's left and downward, in radians. The neck takes two fifths of it.
    pub look: Vec2,
    /// Active full-face `ARKit` expression preset.
    pub expression: ExpressionPreset,
}

/// Weights of a person's face's shapes by name, laid over their [`ExpressionPreset`], on
/// the person's root.
///
/// Each weight is added to what the preset gives that shape, blinks included, and held
/// to 1. A driver that has a face of its own in mind, a scene's expression or a mouth
/// that moves with a line, writes it here each frame. Only the shapes the person's head
/// was cooked with move: at street detail that is the two that blink. Past street detail
/// no shape moves.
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
/// [`PersonClips`] beside it.
#[derive(Component, Clone, Debug)]
pub struct PersonRig(pub anim::Rig);

/// The clips a spawned person can play, on the person's root entity.
#[derive(Component, Clone, Debug, Default)]
pub struct PersonClips(pub anim::ClipSet);

/// Which feet each of a person's clips has down, and the lock that holds a foot that is
/// down where it was put down, on the person's root beside their [`PersonRig`].
///
/// A spawned person whose body has a skeleton to measure is given one. At street detail
/// each frame their pose is held to the ground by it: see [`anim::FootLock`]. A clip it
/// has no contacts for, one a game put in their [`PersonClips`] itself, is played with
/// the feet where the clip has them.
#[derive(Component, Clone, Debug)]
pub struct PersonFeet {
    /// Each clip's feet, by the clip's name: the body's, shared by everybody on it.
    pub contacts: std::sync::Arc<BTreeMap<String, anim::Contacts>>,
    /// The feet held this frame.
    pub lock: anim::FootLock,
}

impl PersonFeet {
    /// The feet of a body, nothing held yet.
    #[must_use]
    pub fn of(body: &cooked::BodyFeet) -> Self {
        Self {
            contacts: std::sync::Arc::clone(&body.contacts),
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

/// Whether a part of that name still casts a shadow under [`ThinShadows`].
#[must_use]
pub fn casts_thin_shadow(name: &str) -> bool {
    !SHADOWLESS.iter().any(|word| name.contains(word))
}

pub(crate) fn thin_shadows(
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
            if !casts_thin_shadow(name.as_str()) {
                commands.entity(part).try_insert(NotShadowCaster);
            }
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

#[allow(
    clippy::type_complexity,
    clippy::too_many_lines,
    reason = "a Bevy system's query is what it reads of a person; one pass over a person's \
              bones and shapes"
)]
pub(crate) fn animate_people(
    time: Res<Time>,
    mut commands: Commands,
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
        // A person nobody can see keeps the pose they had: moving fifty bones marks
        // fifty transforms and every skin under them as changed. So does one the levels
        // leave out this frame, being far off or out of the camera's view. One hidden
        // this frame is posed afresh the first frame they are drawn again.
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
        // Past street detail nobody sees a face: no look, no blink and no shapes.
        let near = level.is_none_or(|level| *level == PersonLevel::Street);
        let t = anim.time;
        let breathe = (t * 1.35).sin();
        // A clip, when the person has the one asked for, is the whole pose, and the feet
        // it has down are those of the clips it is made of.
        let clip = anim
            .clip
            .as_deref()
            .and_then(|name| clips.and_then(|clips| clips.0.get(name)));
        let leaving = anim.leaving.as_ref().and_then(|leaving| {
            let clip = clips?.0.get(&leaving.clip)?;
            let x = leaving.progress.clamp(0.0, 1.0);
            // Eased, so the change neither starts nor ends with a jerk.
            Some((clip, leaving.time, x * x * (3.0 - 2.0 * x)))
        });
        let mut pose = clip.map(|clip| {
            let pose = clip.sample(t);
            match leaving {
                Some((old, at, x)) => old.sample(at).blend(&pose, x),
                None => pose,
            }
        });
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
        // Near, the feet that are down are held where they were put down.
        match (pose.as_mut(), rig.zip(root), feet.as_mut(), down) {
            (Some(pose), Some((rig, root)), Some(feet), Some(down)) if near => {
                let yaw = root.rotation.to_euler(EulerRot::YXZ).0;
                feet.lock
                    .hold(&rig.0, pose, (root.translation, yaw), down, dt);
            }
            (_, _, Some(feet), _) => feet.lock.reset(),
            _ => {}
        }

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
            // A look is turned in the parent's frame, which for a person upright is the
            // world's: left about the vertical, down about the axis through the ears.
            let share = match rest.name {
                "neck_01" => 0.4,
                "head" => 0.6,
                _ => 0.0,
            };
            let look = if near && share > 0.0 && anim.look != Vec2::ZERO {
                Quat::from_rotation_y(anim.look.x * share)
                    * Quat::from_rotation_x(anim.look.y * share)
            } else {
                Quat::IDENTITY
            };
            tf.translation = rest.translation + offset;
            tf.rotation = look * rest.rotation * rot;
        }

        if !near {
            continue;
        }
        // Natural periodic blink every ~3.4s + expressive full-face ARKit preset.
        let blink_phase = t % 3.4;
        let blink_w = if blink_phase < 0.16 {
            ((blink_phase / 0.16) * std::f32::consts::PI).sin()
        } else {
            0.0
        };
        let pulse = 0.55 + 0.45 * (t * 2.2).sin();

        let weight = |name: &str| {
            let laid = face.map_or(0.0, |face| face.weight(name));
            (eval_preset_weight(anim.expression, name, pulse, blink_w) + laid).clamp(0.0, 1.0)
        };
        let blink_l = weight("eyeBlinkLeft");
        let blink_r = weight("eyeBlinkRight");

        if let Ok(mut mmw) = mesh_morphs.get_mut(ch.body_entity)
            && let MeshMorphWeights::Value { weights } = mmw.as_mut()
        {
            for (i, w) in weights.iter_mut().enumerate() {
                let name = ch.morph_names.get(i).map_or("", String::as_str);
                *w = weight(name);
            }
        }

        // The teeth and the tongue drop with the jaw the skin's shapes open.
        for (part, names) in &ch.shaped_parts {
            if let Ok(mut mmw) = mesh_morphs.get_mut(*part)
                && let MeshMorphWeights::Value { weights } = mmw.as_mut()
            {
                for (w, name) in weights.iter_mut().zip(names) {
                    *w = weight(name);
                }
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
                // Between two blinks.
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
}
