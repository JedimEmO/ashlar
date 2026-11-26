//! Spawning a cooked person, and dressing them.
//!
//! Put a [`PersonFile`] on an entity with a transform. When its recipe has loaded the
//! entity is given the recipe's [`PersonBody`], [`PersonHead`] and [`Outfit`], and when
//! the body, the head and every garment of the outfit have loaded the person is spawned
//! under it: skeleton, skin, face, hair and clothes. The entity then carries
//! [`AshlarPerson`], [`PersonClips`] and a [`PersonAnimation`] to drive, and
//! [`PersonSpawned`].
//!
//! A game that has a body, a head and garments of its own, and no recipe, puts a
//! [`PersonBody`], a [`PersonHead`] and an [`Outfit`] on the entity itself.
//!
//! Everybody on one body shares its skin and its maps. Their head is their own: the skin
//! of the head and the neck, the face, the hair, and their colouring, which their whole
//! skin is drawn in over the body's maps. Two people of one colouring on one body share
//! one material for it.
//!
//! What somebody wears is their [`Outfit`], and it can change at any time. The garments
//! taken off are despawned and the ones put on are spawned beside the rest; nothing else
//! of the person is touched, so they keep their pose and their clip. Until every garment
//! of a new outfit has loaded the person wears the old one, and carries [`Dressing`].
//!
//! The skin under what is worn is not drawn. A body's skin is cooked in pieces by region,
//! and a piece is hidden while the garments worn cover every region in it. The hair is
//! cooked with the head, once for each way the garments its person wears clip it, and the
//! cut the outfit asks for is the one drawn.

use std::collections::{BTreeMap, HashMap};

use ashlar_people::{
    BodyRegionMask, HairClipMode, SocketId,
    cooked::{CookedAttach, CookedPart, PartRole, Shown},
};
use bevy::{
    camera::visibility::VisibilityRange,
    light::NotShadowCaster,
    mesh::{
        morph::MeshMorphWeights,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
};

use crate::{
    AnimatePeople, AshlarPerson, BoneRestPose, PersonAnimation, PersonClips, SkinMaterial,
    cooked::{
        AnyMaterial, BodyAsset, BodyLoader, Drawable, GarmentAsset, GarmentLoader, HeadAsset,
        HeadLoader, PersonAsset, PersonLoader, SkinTone,
    },
    known_bone_name,
};

/// Registers the loaders of `.person`, `.body`, `.head` and `.garment` files and the
/// systems that spawn and dress people, in `Update` before [`AnimatePeople`].
/// [`crate::AshlarPeoplePlugin`] adds it; alone it is for an app that draws nothing, and
/// the asset stores of the people's four materials, meshes, maps and inverse bind poses
/// must be there.
#[derive(Default)]
pub struct DressPlugin;

impl Plugin for DressPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<PersonAsset>()
            .init_asset::<BodyAsset>()
            .init_asset::<HeadAsset>()
            .init_asset::<GarmentAsset>()
            .init_asset_loader::<PersonLoader>()
            .init_asset_loader::<BodyLoader>()
            .init_asset_loader::<HeadLoader>()
            .init_asset_loader::<GarmentLoader>()
            .init_resource::<SkinTones>()
            .add_systems(
                Update,
                (read_recipes, spawn_bodies, dress_people)
                    .chain()
                    .before(AnimatePeople),
            );
    }
}

/// A person to spawn from a cooked recipe, on an entity with a transform.
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct PersonFile(pub Handle<PersonAsset>);

/// The body a person is spawned with. A [`PersonFile`] puts its recipe's here.
///
/// The body is spawned once. Changing this after [`PersonSpawned`] changes nothing.
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct PersonBody(pub Handle<BodyAsset>);

/// The head a person is spawned with, cut for their [`PersonBody`]. A [`PersonFile`] puts
/// its recipe's here.
///
/// A person with none is spawned without a head, and one cut for another body is not put
/// on, and the game is warned. Like the body, it is read once, at spawn.
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct PersonHead(pub Handle<HeadAsset>);

/// The skin materials made for people whose colouring is not their body's: one for each
/// body's skin and colouring, so two people of one colouring on one body share it.
#[derive(Resource, Default)]
pub(crate) struct SkinTones(HashMap<(AssetId<SkinMaterial>, [u32; 8]), Handle<SkinMaterial>>);

/// What a person wears, in the order it is put on. A [`PersonFile`] puts its recipe's
/// garments here, and a game changes it to dress them otherwise.
///
/// A garment cut for another body is not put on, and the game is warned once.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Outfit(pub Vec<Handle<GarmentAsset>>);

/// On a person once they have been spawned.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PersonSpawned;

/// On a person whose recipe, body or first outfit did not load.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PersonFailed;

/// On a spawned person while their [`Outfit`] has changed and a garment of it is still
/// loading. They wear what they wore until it has.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Dressing;

/// The recipe whose body and outfit an entity was given.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FromRecipe(AssetId<PersonAsset>);

/// What a spawned person is wearing, and the entities of their body that show or hide
/// with it.
#[derive(Component, Debug)]
pub(crate) struct Wearing {
    /// The skeleton's joints in the bones' order.
    joints: Vec<Entity>,
    /// The body's inverse bind poses, which skinned garments share.
    inverse_bindposes: Handle<SkinnedMeshInverseBindposes>,
    /// What the body's garments must fit.
    fit: u64,
    /// The pieces of skin and the cuts of hair, and when each is shown.
    shown: Vec<(Entity, Shown)>,
    /// The outfit as it was last put on: each garment, and the entities it spawned,
    /// none for one that was refused.
    worn: Vec<(AssetId<GarmentAsset>, Vec<Entity>)>,
}

/// Gives each entity whose [`PersonFile`] has loaded the recipe's body and outfit, and
/// marks the ones whose recipe failed.
pub(crate) fn read_recipes(
    mut commands: Commands,
    people: Query<
        (Entity, &PersonFile, Option<&FromRecipe>),
        (Without<PersonSpawned>, Without<PersonFailed>),
    >,
    recipes: Res<Assets<PersonAsset>>,
    server: Res<AssetServer>,
) {
    for (entity, file, from) in &people {
        match from {
            Some(from) if from.0 == file.0.id() => continue,
            // Another recipe than the one read: what that one gave is not this person.
            Some(_) => {
                commands
                    .entity(entity)
                    .remove::<(PersonBody, PersonHead, Outfit, FromRecipe)>();
                continue;
            }
            None => {}
        }
        if let Some(recipe) = recipes.get(&file.0) {
            commands.entity(entity).insert((
                PersonBody(recipe.body.clone()),
                PersonHead(recipe.head.clone()),
                Outfit(recipe.garments.clone()),
                FromRecipe(file.0.id()),
            ));
        } else if server.load_state(&file.0).is_failed() {
            warn!("a person's recipe did not load: {:?}", file.0.path());
            commands.entity(entity).insert(PersonFailed);
        }
    }
}

/// Whether every garment of `outfit` has loaded or failed; and whether one failed.
fn settled(
    outfit: &[Handle<GarmentAsset>],
    garments: &Assets<GarmentAsset>,
    server: &AssetServer,
) -> (bool, bool) {
    let mut ready = true;
    let mut failed = false;
    for garment in outfit {
        if garments.contains(garment) {
            continue;
        }
        if server.load_state(garment).is_failed() {
            failed = true;
        } else {
            ready = false;
        }
    }
    (ready, failed)
}

/// Spawns each person whose body, head and outfit have loaded, and marks the ones whose
/// body, head or a garment of their first outfit failed.
#[allow(
    clippy::too_many_arguments,
    reason = "a system: the stores a spawn reads and the one it may add a material to"
)]
pub(crate) fn spawn_bodies(
    mut commands: Commands,
    people: Query<
        (Entity, &PersonBody, Option<&PersonHead>, Option<&Outfit>),
        (Without<PersonSpawned>, Without<PersonFailed>),
    >,
    bodies: Res<Assets<BodyAsset>>,
    heads: Res<Assets<HeadAsset>>,
    garments: Res<Assets<GarmentAsset>>,
    mut skins: ResMut<Assets<SkinMaterial>>,
    mut tones: ResMut<SkinTones>,
    server: Res<AssetServer>,
) {
    for (entity, body, head, outfit) in &people {
        let outfit = outfit.map_or(&[][..], |outfit| &outfit.0[..]);
        let Some(asset) = bodies.get(&body.0) else {
            if server.load_state(&body.0).is_failed() {
                warn!("a person's body did not load: {:?}", body.0.path());
                commands.entity(entity).insert(PersonFailed);
            }
            continue;
        };
        let head = match head {
            None => None,
            Some(head) => {
                if let Some(head) = heads.get(&head.0) {
                    Some(head)
                } else {
                    if server.load_state(&head.0).is_failed() {
                        warn!("a person's head did not load: {:?}", head.0.path());
                        commands.entity(entity).insert(PersonFailed);
                    }
                    continue;
                }
            }
        };
        match settled(outfit, &garments, &server) {
            (_, true) => {
                warn!("a garment of a person's first outfit did not load");
                commands.entity(entity).insert(PersonFailed);
            }
            (false, false) => {}
            (true, false) => {
                let head = head.filter(|head| {
                    let fits = head.fits() == asset.fit();
                    if !fits {
                        warn!("a head cut for another body was not put on");
                    }
                    fits
                });
                let skin = head
                    .and_then(|head| head.tone)
                    .and_then(|tone| skin_in(asset, tone, &mut skins, &mut tones));
                let mut wearing = spawn_body(&mut commands, asset, head, skin, entity);
                put_on(&mut commands, &mut wearing, outfit, &garments, entity);
                commands.entity(entity).insert((wearing, PersonSpawned));
            }
        }
    }
}

/// The body's skin material in `tone`: the body's own when it is already that, or one
/// made for it, shared by everybody on the body in that colouring. `None` when the body
/// has no skin of the people's skin material.
fn skin_in(
    body: &BodyAsset,
    tone: SkinTone,
    skins: &mut Assets<SkinMaterial>,
    tones: &mut SkinTones,
) -> Option<Handle<SkinMaterial>> {
    let own = body.parts.iter().find_map(|drawable| {
        match (&drawable.part.shown, &drawable.material) {
            (Shown::Uncovered(_), AnyMaterial::Skin(handle)) => Some(handle.clone()),
            _ => None,
        }
    })?;
    let material = skins.get(&own)?;
    if material.base.base_color.to_linear() == tone.base_color
        && material.extension.params == tone.params
    {
        return Some(own);
    }
    let key = (
        own.id(),
        [
            tone.base_color.red,
            tone.base_color.green,
            tone.base_color.blue,
            tone.base_color.alpha,
            tone.params.x,
            tone.params.y,
            tone.params.z,
            tone.params.w,
        ]
        .map(f32::to_bits),
    );
    if let Some(handle) = tones.0.get(&key) {
        return Some(handle.clone());
    }
    let mut theirs = material.clone();
    theirs.base.base_color = Color::LinearRgba(tone.base_color);
    theirs.extension.params = tone.params;
    let handle = skins.add(theirs);
    tones.0.insert(key, handle.clone());
    Some(handle)
}

/// Puts on each spawned person the outfit they were given since they were last dressed,
/// once every garment of it has loaded.
pub(crate) fn dress_people(
    mut commands: Commands,
    mut people: Query<(Entity, &Outfit, &mut Wearing, Has<Dressing>), With<PersonSpawned>>,
    garments: Res<Assets<GarmentAsset>>,
    server: Res<AssetServer>,
) {
    for (entity, outfit, mut wearing, dressing) in &mut people {
        let same = outfit.0.len() == wearing.worn.len()
            && outfit
                .0
                .iter()
                .zip(&wearing.worn)
                .all(|(wanted, (worn, _))| wanted.id() == *worn);
        if same {
            if dressing {
                commands.entity(entity).remove::<Dressing>();
            }
            continue;
        }
        if !settled(&outfit.0, &garments, &server).0 {
            if !dressing {
                commands.entity(entity).insert(Dressing);
            }
            continue;
        }
        put_on(&mut commands, &mut wearing, &outfit.0, &garments, entity);
        if dressing {
            commands.entity(entity).remove::<Dressing>();
        }
    }
}

/// Changes what `person` wears to `outfit`, every garment of which has loaded or failed:
/// takes off what is not in it, puts on what is new, and shows the skin and the hair
/// that go with it.
fn put_on(
    commands: &mut Commands,
    wearing: &mut Wearing,
    outfit: &[Handle<GarmentAsset>],
    garments: &Assets<GarmentAsset>,
    person: Entity,
) {
    let mut before = std::mem::take(&mut wearing.worn);
    let mut covers = BodyRegionMask::NONE;
    let mut hair = HairClipMode::Full;
    for handle in outfit {
        let id = handle.id();
        let garment = garments.get(id);
        if let Some(garment) = garment.filter(|garment| garment.fits() == wearing.fit) {
            covers = covers.union(garment.covers());
            hair = hair.combine(garment.hair());
        }
        if let Some(at) = before.iter().position(|(worn, _)| *worn == id) {
            wearing.worn.push(before.swap_remove(at));
            continue;
        }
        let entities = match garment {
            Some(garment) if garment.fits() == wearing.fit => garment
                .parts
                .iter()
                .map(|drawable: &Drawable| {
                    spawn_part(
                        commands,
                        &drawable.part,
                        &drawable.mesh,
                        &drawable.material,
                        person,
                        &wearing.joints,
                        &wearing.inverse_bindposes,
                    )
                })
                .collect(),
            Some(garment) => {
                warn!(
                    "a {} cut for another body was not put on: {:?}",
                    garment.slot(),
                    handle.path()
                );
                Vec::new()
            }
            None => {
                warn!("a garment did not load: {:?}", handle.path());
                Vec::new()
            }
        };
        wearing.worn.push((id, entities));
    }
    for (_, entities) in before {
        for entity in entities {
            commands.entity(entity).despawn();
        }
    }
    let cut = hair_cut(
        wearing.shown.iter().filter_map(|(_, shown)| match shown {
            Shown::Hair(clip) => Some(*clip),
            _ => None,
        }),
        hair,
    );
    for &(entity, shown) in &wearing.shown {
        let visible = match shown {
            Shown::Always => true,
            Shown::Uncovered(regions) => covers.0 & regions.0 != regions.0,
            Shown::Hair(clip) => Some(clip) == cut,
        };
        commands.entity(entity).insert(if visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// Which of the cuts of hair a body has to draw when what is worn clips the hair as
/// `wanted`: that cut, or failing it the nearest that clips more, or none.
fn hair_cut(
    cuts: impl Iterator<Item = HairClipMode>,
    wanted: HairClipMode,
) -> Option<HairClipMode> {
    cuts.filter(|cut| *cut >= wanted).min()
}

/// Spawns a body and its head under `root` and puts [`AshlarPerson`], [`PersonClips`] and
/// a [`PersonAnimation`] on it. Every piece of skin is drawn in `skin`, when there is one.
fn spawn_body(
    commands: &mut Commands,
    body: &BodyAsset,
    head: Option<&HeadAsset>,
    skin: Option<Handle<SkinMaterial>>,
    root: Entity,
) -> Wearing {
    let (joints, bone_entities) = spawn_bones(commands, body, root);
    let socket_entities = spawn_sockets(commands, body, &joints);
    let skin = skin.map(AnyMaterial::Skin);
    let mut face = None;
    let mut eyelash_entity = None;
    let mut shown = Vec::new();
    let mut spawn = |commands: &mut Commands, part: &CookedPart, mesh, material| {
        let entity = spawn_part(
            commands,
            part,
            mesh,
            material,
            root,
            &joints,
            &body.inverse_bindposes,
        );
        match part.role {
            PartRole::Body => face = Some(entity),
            PartRole::Lashes => eyelash_entity = Some(entity),
            PartRole::Other => {}
        }
        if part.shown != Shown::Always {
            shown.push((entity, part.shown));
        }
    };
    for drawable in &body.parts {
        let material = match (&drawable.part.shown, &skin) {
            (Shown::Uncovered(_), Some(skin)) => skin,
            _ => &drawable.material,
        };
        spawn(commands, &drawable.part, &drawable.mesh, material);
    }
    if let Some(head) = head {
        for (part, mesh) in &head.skin {
            let material = skin.as_ref().or_else(|| {
                body.parts
                    .iter()
                    .find(|drawable| matches!(drawable.part.shown, Shown::Uncovered(_)))
                    .map(|drawable| &drawable.material)
            });
            if let Some(material) = material {
                spawn(commands, part, mesh, material);
            }
        }
        for drawable in &head.parts {
            spawn(commands, &drawable.part, &drawable.mesh, &drawable.material);
        }
    }
    let mut person = commands.entity(root);
    person.insert((
        PersonClips(body.clips.clone()),
        PersonAnimation::default(),
        AshlarPerson {
            bone_entities,
            socket_entities,
            body_entity: face.unwrap_or(root),
            eyelash_entity,
            morph_names: head
                .map(|head| head.morph_names.clone())
                .unwrap_or_default(),
        },
    ));
    Wearing {
        joints,
        inverse_bindposes: body.inverse_bindposes.clone(),
        fit: body.fit(),
        shown,
        worn: Vec::new(),
    }
}

/// The skeleton, as children of `root`: the bones in order, and each by its name.
fn spawn_bones(
    commands: &mut Commands,
    body: &BodyAsset,
    root: Entity,
) -> (Vec<Entity>, BTreeMap<String, Entity>) {
    let mut joints = Vec::with_capacity(body.bones.len());
    let mut bone_entities = BTreeMap::new();
    for (index, bone) in body.bones.iter().enumerate() {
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
    body: &BodyAsset,
    joints: &[Entity],
) -> BTreeMap<SocketId, Entity> {
    let mut socket_entities = BTreeMap::new();
    for socket in &body.sockets {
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

/// Spawns one part of a body, a head or a garment, drawn in `material`: skinned under
/// `root`, or hung from its bone.
fn spawn_part(
    commands: &mut Commands,
    part: &CookedPart,
    mesh: &Handle<Mesh>,
    material: &AnyMaterial,
    root: Entity,
    joints: &[Entity],
    inverse_bindposes: &Handle<SkinnedMeshInverseBindposes>,
) -> Entity {
    let mut entity = commands.spawn((Name::new(part.name.clone()), Mesh3d(mesh.clone())));
    match material {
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
            joints.get(usize::from(bone)).copied().unwrap_or(root)
        }
    };
    let entity = entity.id();
    commands.entity(parent).add_child(entity);
    entity
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hair_drawn_is_the_cut_asked_for_or_the_nearest_that_clips_more() {
        let cuts = [HairClipMode::Full, HairClipMode::UnderBrim];
        let cut = |wanted| hair_cut(cuts.into_iter(), wanted);
        assert_eq!(cut(HairClipMode::Full), Some(HairClipMode::Full));
        assert_eq!(cut(HairClipMode::UnderBrim), Some(HairClipMode::UnderBrim));
        assert_eq!(
            cut(HairClipMode::CrownCompressed),
            Some(HairClipMode::UnderBrim)
        );
        assert_eq!(
            cut(HairClipMode::TuckedUnderHood),
            None,
            "no cut fits a hood"
        );
        assert_eq!(cut(HairClipMode::Hidden), None);
    }
}
