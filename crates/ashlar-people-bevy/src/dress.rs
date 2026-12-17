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
use std::sync::{Arc, Weak};

use ashlar_bevy::CustomMaterial;
use ashlar_people::{
    BodyRegionMask, BoneRole, HairClipMode, SocketId,
    cooked::{CookedAttach, CookedBone, CookedPart, PartRole, Shown, motion_bone},
};
use bevy::{
    asset::{StrongHandle, UntypedAssetId, UntypedHandle},
    camera::visibility::DynamicSkinnedMeshBounds,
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
        HeadLoader, MapLoader, PersonAsset, PersonLoader, SkinTone,
    },
    distant::{DistantMaterial, Merged, MergedKey, MergedMeshes, merged, shows},
    known_bone_name,
    levels::{PartLevels, PersonLevel},
    materials::{
        AshlarPersonMaterials, DistantMaterialRequest, MaterialsInUse, PersonMaterialRequest,
        SkinVariant, warn_late_materials,
    },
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
        // The loaders take the game's provider as it is now; one inserted later is warned of.
        let materials = app
            .world()
            .get_resource::<AshlarPersonMaterials>()
            .map(|given| Arc::clone(&given.0));
        app.init_asset::<PersonAsset>()
            .init_asset::<BodyAsset>()
            .init_asset::<HeadAsset>()
            .init_asset::<GarmentAsset>()
            .init_asset_loader::<PersonLoader>()
            .init_asset_loader::<MapLoader>()
            .register_asset_loader(BodyLoader {
                materials: materials.clone(),
            })
            .register_asset_loader(HeadLoader {
                materials: materials.clone(),
            })
            .register_asset_loader(GarmentLoader {
                materials: materials.clone(),
            })
            .insert_resource(MaterialsInUse(materials))
            .init_resource::<SkinTones>()
            .init_resource::<HeadSkins>()
            .init_resource::<MergedMeshes>()
            .add_systems(
                Update,
                (
                    // After the drives are applied, so a person spawned is posed in the
                    // frame after by what their driver writes then, and never by a drive
                    // written before they had clips.
                    (
                        read_recipes,
                        spawn_bodies,
                        dress_people,
                        swap_heads,
                        let_go_of_skins,
                        mark_ready,
                    )
                        .chain()
                        .after(crate::DrivePeople::Apply)
                        .before(AnimatePeople),
                    warn_late_materials
                        .run_if(resource_exists_and_changed::<AshlarPersonMaterials>),
                ),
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

/// A head a person is drawn with in place of their [`PersonHead`] while this is on them:
/// one cooked for close-ups, with more of the face's shapes and finer maps.
///
/// Put it on a spawned person and their head is changed for this one once it has loaded,
/// with nothing else of them touched; take it off and they have their own again. Putting
/// it on with a handle just asked for is what loads it, and taking it off drops it, so a
/// head held for a close-up is held only while one is wanted. It must be cut for the
/// person's body, as their own head is, or it is not put on and the game is warned.
///
/// A head with no pieces for further off is drawn at street detail only; past it the
/// person is drawn from their own head's pieces.
#[derive(Component, Clone, Debug)]
pub struct CloseUp(pub Handle<HeadAsset>);

/// Weak-handle cache of per-tone skin materials, automatically freeing VRAM once no
/// spawned person uses that tone. Keyed by the skin the tone is of, the people's or a
/// game's.
#[derive(Resource, Default)]
pub(crate) struct SkinTones(HashMap<(UntypedAssetId, [u32; 8]), Held>);

/// Weak-handle cache of per-head custom-map skin materials, automatically freeing VRAM
/// once no spawned person wears that close-up head. Keyed by the skin under the head, the
/// people's or a game's.
#[derive(Resource, Default)]
pub(crate) struct HeadSkins(HashMap<(UntypedAssetId, AssetId<Image>), Held>);

/// A skin material made for a variant, held no longer than somebody wears it.
pub(crate) enum Held {
    /// One of the people's, held weakly.
    Own(Weak<StrongHandle>),
    /// A game's, with what its provider was asked. A [`CustomMaterial`] cannot be held
    /// weakly, so it is let go of once nothing else holds it, by [`let_go_of_skins`].
    Custom(AnyMaterial),
}

impl Held {
    /// The people's skin material held, while somebody wears it.
    fn own(&self) -> Option<Handle<SkinMaterial>> {
        match self {
            Self::Own(weak) => weak.upgrade().map(Handle::Strong),
            Self::Custom(_) => None,
        }
    }

    /// The game's material held.
    fn custom(&self) -> Option<AnyMaterial> {
        match self {
            Self::Own(_) => None,
            Self::Custom(material) => Some(material.clone()),
        }
    }

    /// Whether somebody still wears it. A game's material is held by this cache too.
    fn worn(&self) -> bool {
        match self {
            Self::Own(weak) => weak.strong_count() > 0,
            Self::Custom(AnyMaterial::Custom { material, .. }) => match material.untyped() {
                UntypedHandle::Strong(strong) => Arc::strong_count(strong) > 1,
                UntypedHandle::Uuid { .. } => true,
            },
            Self::Custom(_) => false,
        }
    }

    fn is_own(&self) -> bool {
        matches!(self, Self::Own(_))
    }
}

/// Puts [`PersonReady`] on each spawned person all of whose parts are in their stores,
/// and takes it off one who has something new to draw that is not.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
pub(crate) fn mark_ready(
    mut commands: Commands,
    people: Query<(Entity, Ref<Wearing>, Has<PersonReady>), With<PersonSpawned>>,
    children: Query<&Children>,
    parts: Query<(&Mesh3d, &PartMaterial), With<PersonPart>>,
    server: Res<AssetServer>,
) {
    for (root, wearing, marked) in &people {
        if marked && !wearing.is_changed() {
            continue;
        }
        let ready = children
            .iter_descendants(root)
            .filter_map(|entity| parts.get(entity).ok())
            .all(|(mesh, material)| {
                loaded_or_failed(&server, mesh.0.id().untyped())
                    && loaded_or_failed(&server, material.0)
            });
        if ready && !marked {
            commands.entity(root).insert(PersonReady);
        } else if !ready && marked {
            commands.entity(root).remove::<PersonReady>();
        }
    }
}

/// Whether the server is done with `id` and everything it depends on, either way. An
/// asset the server does not know, one added to its store directly, is in its store
/// already. As `ashlar-bevy` decides it for a building.
fn loaded_or_failed(server: &AssetServer, id: UntypedAssetId) -> bool {
    use bevy::asset::{LoadState, RecursiveDependencyLoadState};
    !matches!(
        server.get_load_states(id),
        Some(
            (LoadState::Loading, _, _)
                | (LoadState::Loaded, _, RecursiveDependencyLoadState::Loading)
        )
    )
}

/// Lets go of the game's skin variants that nobody wears any more, so they are freed as
/// the people's own are.
pub(crate) fn let_go_of_skins(mut tones: ResMut<SkinTones>, mut head_skins: ResMut<HeadSkins>) {
    let unworn = |held: &Held| !held.is_own() && !held.worn();
    if tones.0.values().any(unworn) {
        tones.0.retain(|_, held| !unworn(held));
    }
    if head_skins.0.values().any(unworn) {
        head_skins.0.retain(|_, held| !unworn(held));
    }
}

/// The stores a person's merged meshes go to, and the material they are drawn in, made
/// the first time anybody is spawned.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct DistantStores<'w, 's> {
    meshes: ResMut<'w, Assets<Mesh>>,
    merged: ResMut<'w, MergedMeshes>,
    standard: ResMut<'w, Assets<StandardMaterial>>,
    material: Option<ResMut<'w, DistantMaterial>>,
    made: Local<'s, Option<Handle<StandardMaterial>>>,
    provider: Res<'w, MaterialsInUse>,
    server: Res<'w, AssetServer>,
    /// The game's, asked of its provider the first time anybody is spawned.
    game: Local<'s, Option<GameDistant>>,
}

/// What a game's provider gave for the distant levels, once asked: `None` for nothing.
pub(crate) struct GameDistant(Option<CustomMaterial>);

impl DistantStores<'_, '_> {
    /// The material everybody past street detail is drawn in: the game's when its provider
    /// gives one, otherwise the people's.
    fn material(&mut self) -> AnyMaterial {
        let game = self.game.get_or_insert_with(|| {
            GameDistant(self.provider.0.as_ref().and_then(|provider| {
                provider.distant_material(&DistantMaterialRequest::new(&self.server))
            }))
        });
        if let Some(material) = &game.0 {
            return AnyMaterial::Custom {
                material: material.clone(),
                asked: None,
            };
        }
        if let Some(material) = &self.material {
            return AnyMaterial::Standard(material.0.clone());
        }
        AnyMaterial::Standard(
            self.made
                .get_or_insert_with(|| self.standard.add(DistantMaterial::material()))
                .clone(),
        )
    }
}

/// What a person wears, in the order it is put on. A [`PersonFile`] puts its recipe's
/// garments here, and a game changes it to dress them otherwise.
///
/// A garment cut for another body is not put on, and the game is warned once.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Outfit(pub Vec<Handle<GarmentAsset>>);

/// On every drawn part of a spawned person: their skin's pieces, their head's parts, what
/// they wear.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PersonPart {
    /// How many triangles its mesh has. A mesh on the GPU cannot be read back to count
    /// them.
    pub triangles: u32,
    /// Which levels it is drawn at; [`crate::levels`] gives it the range they come to.
    pub levels: PartLevels,
}

/// The material a part of a person was spawned in, the people's or a game's, for
/// [`PersonReady`] to wait on.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct PartMaterial(UntypedAssetId);

/// On a spawned person's root while everything they draw is in its store.
///
/// That is, for every part they draw, their skin's pieces, their head's parts, what they
/// wear, and the merged meshes of every level past street detail: its mesh, its material,
/// the people's own or a game's (with the skin variants a provider makes as people are
/// spawned, which reach their store a frame or more later), and the maps that material
/// reads. For a game's material those are the fields its type marks `#[dependency]` and
/// what its provider loads through [`crate::PersonMaterialRequest::load`]. A map that
/// failed to load counts as done, so a missing file does not hold a loading screen
/// forever; Bevy logs the failure.
///
/// It is looked at again whenever what they draw changes. It stays while a new outfit is
/// still loading ([`Dressing`]), since they draw the old one until it has. It is taken off
/// in the frame anything new they draw is not yet in its store, such as a [`CloseUp`] head
/// whose skin a game's provider makes, and put back once it is. Every level is covered
/// from the start, so a change of level never takes it off.
///
/// Like `ashlar_bevy::AshlarReady` for buildings, it says nothing of the render world: a
/// pipeline still compiles on the first frames that draw a new material.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PersonReady;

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
pub(crate) struct FromRecipe(pub(crate) AssetId<PersonAsset>);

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
    /// The parts of what is worn that have shapes, and the names of their shapes: hair
    /// and clothes that came with a character of its own, moved by its face and swung.
    worn_shaped: Vec<(Entity, Vec<String>)>,
    /// The names of the sways of what is worn.
    worn_sways: Vec<String>,
    /// What was spawned under the root with the body: the skeleton's roots, the skinned
    /// parts and the merged meshes. Taking the person away despawns these and what they
    /// wear, and nothing the game put there.
    pub(crate) spawned: Vec<Entity>,
    /// The meshes of the mid level, the far level, and the far level with no shadow, when
    /// the person has pieces for them.
    levels: Option<[Entity; 3]>,
    /// What the person's merged meshes are merged from, but their outfit.
    body: AssetId<BodyAsset>,
    head: Option<AssetId<HeadAsset>>,
    /// The head drawn: their own, or a [`CloseUp`]'s.
    drawn_head: Option<AssetId<HeadAsset>>,
    /// Whether the eyes are turned by the shapes of the head drawn.
    eyes_of_head: bool,
    /// The entities of the head drawn, and whether each is skinned under the root rather
    /// than hung from a bone.
    head_parts: Vec<(Entity, bool)>,
    /// What the skin of the head is drawn in.
    head_skin: Option<AnyMaterial>,
    /// What the colours of the body's skin past street detail are multiplied by: the
    /// person's colouring over the body's own.
    tint: Vec3,
}

impl Wearing {
    /// Everything spawned for the person: what [`Wearing::spawned`] holds and every
    /// garment's parts.
    pub(crate) fn everything(&self) -> impl Iterator<Item = Entity> + '_ {
        self.spawned
            .iter()
            .chain(
                self.head_parts
                    .iter()
                    .filter(|(_, skinned)| *skinned)
                    .map(|(entity, _)| entity),
            )
            .chain(self.worn.iter().flat_map(|(_, entities)| entities))
            .copied()
    }
}

/// What putting on clothes needs beside the person: the stores the merged meshes go to,
/// their body and their head.
pub(crate) struct Merging<'a> {
    pub(crate) meshes: &'a mut Assets<Mesh>,
    pub(crate) merged: &'a mut MergedMeshes,
    pub(crate) bodies: &'a Assets<BodyAsset>,
    pub(crate) heads: &'a Assets<HeadAsset>,
}

/// Gives each entity whose [`PersonFile`] has loaded the recipe's body and outfit, and
/// marks the ones whose recipe failed.
pub(crate) fn read_recipes(
    mut commands: Commands,
    mut people: Query<
        (
            Entity,
            &PersonFile,
            Option<&FromRecipe>,
            Option<&mut crate::presence::PersonNear>,
        ),
        (Without<PersonSpawned>, Without<PersonFailed>),
    >,
    recipes: Res<Assets<PersonAsset>>,
    server: Res<AssetServer>,
) {
    for (entity, file, from, near) in &mut people {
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
            // One coming back near comes back in what they wore when they went.
            let outfit = near.and_then(|mut near| near.take_outfit()).map_or_else(
                || recipe.garments.clone(),
                |paths| paths.into_iter().map(|path| server.load(path)).collect(),
            );
            let mut person = commands.entity(entity);
            person.insert((
                PersonBody(recipe.body.clone()),
                Outfit(outfit),
                FromRecipe(file.0.id()),
            ));
            if let Some(head) = &recipe.head {
                person.insert(PersonHead(head.clone()));
            }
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

/// Resolves an optional handle from `assets`, marking `entity` as [`PersonFailed`] if the
/// handle failed to load. Returns `Ok(None)` when absent, `Ok(Some(&T))` when loaded, and
/// `Err(())` while still loading or after failure.
fn resolve_optional<'a, T: Asset>(
    handle: Option<&Handle<T>>,
    assets: &'a Assets<T>,
    server: &AssetServer,
    entity: Entity,
    kind: &str,
    commands: &mut Commands,
) -> Result<Option<&'a T>, ()> {
    let Some(handle) = handle else {
        return Ok(None);
    };
    if let Some(asset) = assets.get(handle) {
        return Ok(Some(asset));
    }
    if server.load_state(handle).is_failed() {
        warn!("a person's {kind} did not load: {:?}", handle.path());
        commands.entity(entity).insert(PersonFailed);
    }
    Err(())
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
        (
            Entity,
            &PersonBody,
            Option<&PersonHead>,
            Option<&Outfit>,
            Has<crate::presence::PersonNear>,
            Has<crate::PersonDrive>,
        ),
        (Without<PersonSpawned>, Without<PersonFailed>),
    >,
    bodies: Res<Assets<BodyAsset>>,
    heads: Res<Assets<HeadAsset>>,
    garments: Res<Assets<GarmentAsset>>,
    mut skins: ResMut<Assets<SkinMaterial>>,
    mut tones: ResMut<SkinTones>,
    mut head_skins: ResMut<HeadSkins>,
    server: Res<AssetServer>,
    mut distant: DistantStores,
    presence: Option<Res<crate::presence::PresenceSettings>>,
) {
    let mut budget = crate::presence::SpawnBudget::of(presence.as_deref());
    for (entity, body, head, outfit, near, driven) in &people {
        let outfit = outfit.map_or(&[][..], |outfit| &outfit.0[..]);
        let head_id = head.map(|head| head.0.id());
        let Ok(Some(asset)) = resolve_optional(
            Some(&body.0),
            &bodies,
            &server,
            entity,
            "body",
            &mut commands,
        ) else {
            continue;
        };
        let Ok(head) = resolve_optional(
            head.map(|h| &h.0),
            &heads,
            &server,
            entity,
            "head",
            &mut commands,
        ) else {
            continue;
        };
        match settled(outfit, &garments, &server) {
            (_, true) => {
                warn!("a garment of a person's first outfit did not load");
                commands.entity(entity).insert(PersonFailed);
            }
            (false, false) => {}
            (true, false) => {
                if !budget.take(near) {
                    continue;
                }
                let head = head.filter(|head| {
                    let fits = head.fits() == asset.fit();
                    if !fits {
                        warn!("a head cut for another body was not put on");
                    }
                    fits
                });
                let tone = head.and_then(|head| head.tone);
                let skin =
                    tone.and_then(|tone| skin_in(asset, tone, (&mut skins, &server), &mut tones));
                let face_skin = head.and_then(|head| {
                    let under = skin.clone().or_else(|| body_skin(asset));
                    head_skin_in(under.as_ref(), head, (&mut skins, &server), &mut head_skins)
                });
                let material = distant.material();
                let mut wearing = spawn_body(
                    &mut commands,
                    (asset, body.0.id()),
                    head.zip(head_id),
                    (skin, face_skin),
                    material,
                    entity,
                );
                if let Some(tone) = tone {
                    let own = asset.skin_base.max(Vec3::splat(1e-4));
                    wearing.tint = Vec3::new(
                        tone.base_color.red,
                        tone.base_color.green,
                        tone.base_color.blue,
                    ) / own;
                }
                let DistantStores { meshes, merged, .. } = &mut distant;
                put_on(
                    &mut commands,
                    &mut wearing,
                    outfit,
                    &garments,
                    entity,
                    &mut Merging {
                        meshes,
                        merged,
                        bodies: &bodies,
                        heads: &heads,
                    },
                );
                commands
                    .entity(entity)
                    .insert((wearing, PersonSpawned, crate::Unposed));
                if driven {
                    // Their driver writes them in their clip in the frame after; until
                    // then they are not drawn, and not drawn standing in no clip at all.
                    commands.entity(entity).insert(Visibility::Hidden);
                }
            }
        }
    }
}

/// The body's skin material in `tone`: the body's own when it is already that, or one
/// made for it, shared by everybody on the body in that colouring. `None` when the body
/// has no skin of the people's skin material or of a game's made for a skin.
fn skin_in(
    body: &BodyAsset,
    tone: SkinTone,
    (skins, server): (&mut Assets<SkinMaterial>, &AssetServer),
    tones: &mut SkinTones,
) -> Option<AnyMaterial> {
    let key = |id: UntypedAssetId| {
        (
            id,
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
        )
    };
    let own = match body_skin(body)? {
        AnyMaterial::Skin(own) => own,
        game => return game_skin_in(game, tone, server, tones, key),
    };
    let material = skins.get(&own)?;
    if material.base.base_color.to_linear() == tone.base_color
        && material.extension.uniform.params == tone.params
    {
        return Some(AnyMaterial::Skin(own));
    }
    let key = key(own.id().untyped());
    if let Some(handle) = tones.0.get(&key).and_then(Held::own) {
        return Some(AnyMaterial::Skin(handle));
    }
    tones.0.retain(|_, held| held.worn());
    let mut theirs = material.clone();
    theirs.base.base_color = Color::LinearRgba(tone.base_color);
    theirs.extension.uniform.params = tone.params;
    let handle = skins.add(theirs);
    if let Handle::Strong(strong) = &handle {
        tones.0.insert(key, Held::Own(Arc::downgrade(strong)));
    }
    Some(AnyMaterial::Skin(handle))
}

/// A game's skin material, `game`, in `tone`: its own when it is already that, or the one
/// its provider gives for the tone, shared by everybody on the body in that colouring. The
/// game's own when the provider gives none.
fn game_skin_in(
    game: AnyMaterial,
    tone: SkinTone,
    server: &AssetServer,
    tones: &mut SkinTones,
    key: impl Fn(UntypedAssetId) -> (UntypedAssetId, [u32; 8]),
) -> Option<AnyMaterial> {
    let AnyMaterial::Custom {
        material,
        asked: Some(asked),
    } = &game
    else {
        return None;
    };
    let LinearRgba {
        red,
        green,
        blue,
        alpha,
    } = tone.base_color;
    let base_color = [red, green, blue, alpha];
    let params = tone.params.to_array();
    // As the people's own skin is compared: the tone is copied from a cooked file, so the
    // same colouring is the same bits.
    if Vec4::from_array(asked.cooked.base.base_color) == Vec4::from_array(base_color)
        && asked.skin_params().map(Vec4::from_array) == Some(tone.params)
    {
        return Some(game);
    }
    let key = key(material.id());
    if let Some(held) = tones.0.get(&key).and_then(Held::custom) {
        return Some(held);
    }
    let theirs = asked.variant(SkinVariant::Toned, base_color, Some(params), None);
    let Some(made) = asked
        .provider
        .material(&mut PersonMaterialRequest::spawning(&theirs, server))
    else {
        return Some(game);
    };
    let made = AnyMaterial::Custom {
        material: made,
        asked: Some(Arc::new(theirs)),
    };
    tones.0.retain(|_, held| held.worn());
    tones.0.insert(key, Held::Custom(made.clone()));
    Some(made)
}

/// The body's own skin material, when its skin is drawn in the people's skin material or
/// in a game's made for a skin.
fn body_skin(body: &BodyAsset) -> Option<AnyMaterial> {
    body.parts.iter().find_map(
        |drawable| match (&drawable.part.shown, &drawable.material) {
            (Shown::Uncovered(_), AnyMaterial::Skin(handle)) => {
                Some(AnyMaterial::Skin(handle.clone()))
            }
            (
                Shown::Uncovered(_),
                game @ AnyMaterial::Custom {
                    asked: Some(asked), ..
                },
            ) if asked.is_skin() => Some(game.clone()),
            _ => None,
        },
    )
}

/// The skin material a head with a colour map of its own is drawn in, when it is put on a
/// person whose skin is drawn in `skin`: `skin` with the head's map in place of the body's,
/// at the map's own colour, since the map is in the person's colouring already. `None` for
/// a head with no map of its own, which is drawn in `skin`, and for a skin of a game's
/// whose provider gives none for the map.
fn head_skin_in(
    skin: Option<&AnyMaterial>,
    head: &HeadAsset,
    (skins, server): (&mut Assets<SkinMaterial>, &AssetServer),
    made: &mut HeadSkins,
) -> Option<AnyMaterial> {
    let (skin, map) = (skin?, head.skin_map.as_ref()?);
    let skin = match skin {
        AnyMaterial::Skin(skin) => skin,
        AnyMaterial::Custom {
            material,
            asked: Some(asked),
        } if asked.is_skin() => {
            let key = (material.id(), map.id());
            if let Some(held) = made.0.get(&key).and_then(Held::custom) {
                return Some(held);
            }
            let theirs = asked.variant(SkinVariant::HeadMap, [1.0; 4], None, Some(map.clone()));
            let game = asked
                .provider
                .material(&mut PersonMaterialRequest::spawning(&theirs, server))?;
            let game = AnyMaterial::Custom {
                material: game,
                asked: Some(Arc::new(theirs)),
            };
            made.0.retain(|_, held| held.worn());
            made.0.insert(key, Held::Custom(game.clone()));
            return Some(game);
        }
        _ => return None,
    };
    let key = (skin.id().untyped(), map.id());
    if let Some(handle) = made.0.get(&key).and_then(Held::own) {
        return Some(AnyMaterial::Skin(handle));
    }
    made.0.retain(|_, held| held.worn());
    let mut theirs = skins.get(skin)?.clone();
    theirs.base.base_color_texture = Some(map.clone());
    theirs.base.base_color = Color::WHITE;
    let handle = skins.add(theirs);
    if let Handle::Strong(strong) = &handle {
        made.0.insert(key, Held::Own(Arc::downgrade(strong)));
    }
    Some(AnyMaterial::Skin(handle))
}

/// Puts on each spawned person the outfit they were given since they were last dressed,
/// once every garment of it has loaded.
pub(crate) fn dress_people(
    mut commands: Commands,
    mut people: Query<(Entity, &Outfit, &mut Wearing, Has<Dressing>), With<PersonSpawned>>,
    garments: Res<Assets<GarmentAsset>>,
    server: Res<AssetServer>,
    (bodies, heads): (Res<Assets<BodyAsset>>, Res<Assets<HeadAsset>>),
    (mut meshes, mut merged): (ResMut<Assets<Mesh>>, ResMut<MergedMeshes>),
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
        put_on(
            &mut commands,
            &mut wearing,
            &outfit.0,
            &garments,
            entity,
            &mut Merging {
                meshes: &mut meshes,
                merged: &mut merged,
                bodies: &bodies,
                heads: &heads,
            },
        );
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
    merging: &mut Merging<'_>,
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
                        (&drawable.part, &drawable.mesh, drawable.triangles),
                        &drawable.material,
                        person,
                        &wearing.joints,
                        &wearing.inverse_bindposes,
                        wearing.levels.is_some(),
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
            commands.entity(entity).try_despawn();
        }
    }
    shape_and_sway(commands, wearing, garments, person, merging.bodies);
    let cut = hair_cut(
        wearing.shown.iter().filter_map(|(_, shown)| match shown {
            Shown::Hair(clip) => Some(*clip),
            _ => None,
        }),
        hair,
    );
    for &(entity, shown) in &wearing.shown {
        commands
            .entity(entity)
            .insert(if shows(shown, covers, cut) {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
    }
    if let Some(levels) = wearing.levels {
        let worn: Vec<AssetId<GarmentAsset>> = outfit
            .iter()
            .map(Handle::id)
            .filter(|id| {
                garments
                    .get(*id)
                    .is_some_and(|garment| garment.fits() == wearing.fit)
            })
            .collect();
        let made = merge(wearing, &worn, garments, covers, cut, merging);
        let kinds = [PartLevels::Mid, PartLevels::Far, PartLevels::Faint];
        for (entity, levels) in levels.into_iter().zip(kinds) {
            let (mesh, triangles) = &made[usize::from(levels != PartLevels::Mid)];
            let mut entity = commands.entity(entity);
            match mesh {
                Some(mesh) => {
                    entity.insert((
                        Mesh3d(mesh.clone()),
                        PersonPart {
                            triangles: *triangles,
                            levels,
                        },
                    ));
                }
                None => {
                    entity.remove::<(Mesh3d, PersonPart)>();
                }
            }
        }
    }
}

/// Gives `person` the shapes and the sways of what they now wear: each part of a garment
/// that has shapes takes the weights of the face's shapes and of the sways of the same
/// names, and what a garment swings is swung with what the body does.
///
/// The library's own garments have neither. The hair and the clothes a character of its
/// own came with do.
fn shape_and_sway(
    commands: &mut Commands,
    wearing: &mut Wearing,
    garments: &Assets<GarmentAsset>,
    person: Entity,
    bodies: &Assets<BodyAsset>,
) {
    let mut shaped = Vec::new();
    let mut swung = Vec::new();
    for (id, entities) in &wearing.worn {
        let Some(garment) = garments.get(*id) else {
            continue;
        };
        if entities.is_empty() {
            continue;
        }
        for (entity, drawable) in entities.iter().zip(&garment.parts) {
            if drawable.part.morph_weights > 0 && !drawable.shapes.is_empty() {
                shaped.push((*entity, drawable.shapes.clone()));
            }
        }
        for sway in &garment.sways {
            if !swung
                .iter()
                .any(|held: &ashlar_people::cooked::CookedSway| held.name == sway.name)
            {
                swung.push(sway.clone());
            }
        }
    }
    // A change of clothes that changes neither leaves the person as they are: marking
    // them changed puts what swings back at rest and starts their pose afresh.
    let names: Vec<String> = swung.iter().map(|sway| sway.name.clone()).collect();
    let same_shapes = shaped
        .iter()
        .map(|(entity, _)| entity)
        .eq(wearing.worn_shaped.iter().map(|(entity, _)| entity));
    if same_shapes && names == wearing.worn_sways {
        return;
    }
    wearing.worn_sways = names;
    let gone: Vec<Entity> = std::mem::replace(&mut wearing.worn_shaped, shaped.clone())
        .into_iter()
        .map(|(entity, _)| entity)
        .collect();
    let body = bodies.get(wearing.body);
    let sways = crate::Sways::with(
        body.and_then(|body| body.sways.as_ref()),
        body.and_then(|body| crate::Sways::of(&swung, &body.bones)),
    );
    commands
        .entity(person)
        .queue(move |mut person: EntityWorldMut| {
            if let Some(mut known) = person.get_mut::<AshlarPerson>() {
                known
                    .shaped_parts
                    .retain(|(entity, _)| !gone.contains(entity));
                known.shaped_parts.extend(shaped);
            }
            match sways {
                Some(sways) => {
                    person.insert(sways);
                }
                None => {
                    person.remove::<crate::Sways>();
                }
            }
        });
}

/// The merged meshes of a person wearing `worn`, which fit them, with what that covers
/// and the cut of hair it asks for: made, or the ones somebody else in the same body,
/// head and outfit already has.
fn merge(
    wearing: &Wearing,
    worn: &[AssetId<GarmentAsset>],
    garments: &Assets<GarmentAsset>,
    covers: BodyRegionMask,
    cut: Option<HairClipMode>,
    merging: &mut Merging<'_>,
) -> Merged {
    let key = MergedKey {
        body: wearing.body.untyped(),
        head: wearing.head.map(AssetId::untyped),
        garments: worn.iter().map(|id| id.untyped()).collect(),
    };
    if let Some(held) = merging.merged.get(&key) {
        return held;
    }
    let body = merging.bodies.get(wearing.body);
    let head = wearing.head.and_then(|head| merging.heads.get(head));
    let pieces = || {
        let body = body
            .into_iter()
            .flat_map(|body| &body.distant)
            .map(|piece| (piece, if piece.skin { wearing.tint } else { Vec3::ONE }));
        let head = head
            .into_iter()
            .flat_map(|head| &head.distant)
            .map(|piece| (piece, Vec3::ONE));
        let clothes = worn
            .iter()
            .filter_map(|id| garments.get(*id))
            .flat_map(|garment| &garment.distant)
            .map(|piece| (piece, Vec3::ONE));
        body.chain(head)
            .chain(clothes)
            .filter(|(piece, _)| shows(piece.shown, covers, cut))
    };
    let mut made = Merged::default();
    for (level, slot) in made.iter_mut().enumerate() {
        if let Some((mesh, triangles)) = merged(pieces(), level) {
            *slot = (Some(merging.meshes.add(mesh)), triangles);
        }
    }
    merging.merged.keep(key, &made);
    made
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
/// a [`PersonAnimation`] on it. Every piece of skin is drawn in `skin`, when there is one,
/// but the head's, which is drawn in `face_skin` when the head has a colour map of its own.
/// When the body, and the head if there is one, have pieces past street detail, the
/// meshes of the mid and the far level are spawned too, drawn in `distant`, and are given
/// what they draw when the person is dressed.
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the body's parts and the head's, which share what they note"
)]
fn spawn_body(
    commands: &mut Commands,
    (body, body_id): (&BodyAsset, AssetId<BodyAsset>),
    head: Option<(&HeadAsset, AssetId<HeadAsset>)>,
    (skin, face_skin): (Option<AnyMaterial>, Option<AnyMaterial>),
    distant: AnyMaterial,
    root: Entity,
) -> Wearing {
    let (joints, bone_entities) = spawn_bones(commands, body, root);
    let socket_entities = spawn_sockets(commands, body, &joints);
    let leveled = !body.distant.is_empty() && head.is_none_or(|(head, _)| !head.distant.is_empty());
    let mut spawned: Vec<Entity> = body
        .bones
        .iter()
        .zip(&joints)
        .filter(|(bone, _)| bone.parent.is_none())
        .map(|(_, joint)| *joint)
        .collect();
    let mut face = None;
    let mut eyelash_entity = None;
    let mut shown = Vec::new();
    // A body cooked whole has other parts with shapes of their own, which take the
    // weights the skin's shapes of the same names have.
    let mut body_shaped = Vec::new();
    let mut spawn = |commands: &mut Commands, part: &CookedPart, mesh, triangles, material| {
        let entity = spawn_part(
            commands,
            (part, mesh, triangles),
            material,
            root,
            &joints,
            &body.inverse_bindposes,
            leveled,
        );
        match part.role {
            PartRole::Body => face = Some(entity),
            PartRole::Lashes => eyelash_entity = Some(entity),
            PartRole::Other => {}
        }
        if part.shown != Shown::Always {
            shown.push((entity, part.shown));
        }
        if part.attach == CookedAttach::Skin {
            spawned.push(entity);
        }
        entity
    };
    for drawable in &body.parts {
        let material = match (&drawable.part.shown, &skin) {
            (Shown::Uncovered(_), Some(skin)) => skin,
            _ => &drawable.material,
        };
        let entity = spawn(
            commands,
            &drawable.part,
            &drawable.mesh,
            drawable.triangles,
            material,
        );
        if drawable.part.role == PartRole::Other
            && drawable.part.morph_weights > 0
            && !drawable.shapes.is_empty()
        {
            body_shaped.push((entity, drawable.shapes.clone()));
        }
    }
    let head_skin = skin.clone().or_else(|| {
        body.parts
            .iter()
            .find(|drawable| matches!(drawable.part.shown, Shown::Uncovered(_)))
            .map(|drawable| drawable.material.clone())
    });
    let drawn = head.map(|(head, _)| {
        spawn_head(
            commands,
            head,
            face_skin.as_ref().or(head_skin.as_ref()),
            root,
            (&joints, &body.inverse_bindposes),
            leveled,
        )
    });
    let mut shaped_parts = body_shaped;
    if let Some(drawn) = &drawn {
        face = drawn.face.or(face);
        eyelash_entity = drawn.lashes.or(eyelash_entity);
        shaped_parts.extend(drawn.shaped.iter().cloned());
        shown.extend(drawn.shown.iter().copied());
    }
    let levels = leveled.then(|| {
        let levels = spawn_levels(commands, body, &joints, &distant, root);
        spawned.extend(levels);
        levels
    });
    let mut person = commands.entity(root);
    if let Some(feet) = &body.feet {
        person.insert((
            crate::PersonRig(feet.rig.clone()),
            crate::PersonFeet::of(feet),
        ));
    }
    let eyes = body.eye_shapes.or_else(|| {
        head.filter(|_| body.eyes_of_head)
            .and_then(|(head, _)| head.eye_shapes)
    });
    if let Some(eyes) = eyes {
        person.insert(eyes);
    }
    if let Some(sways) = &body.sways {
        person.insert(sways.clone());
    }
    person.insert((
        PersonClips(Arc::clone(&body.clips)),
        PersonAnimation::default(),
        PersonLevel::default(),
        AshlarPerson {
            bone_entities,
            socket_entities,
            body_entity: face.unwrap_or(root),
            eyelash_entity,
            // With no head, the body's own skin carries the shapes: a character cooked
            // whole has its shape keys there.
            morph_names: head.map_or_else(
                || {
                    body.parts
                        .iter()
                        .find(|drawable| drawable.part.role == PartRole::Body)
                        .map(|drawable| drawable.shapes.clone())
                        .unwrap_or_default()
                },
                |(head, _)| head.morph_names.clone(),
            ),
            shaped_parts,
        },
    ));
    Wearing {
        joints,
        inverse_bindposes: body.inverse_bindposes.clone(),
        fit: body.fit(),
        shown,
        worn: Vec::new(),
        worn_shaped: Vec::new(),
        worn_sways: Vec::new(),
        spawned,
        levels,
        body: body_id,
        eyes_of_head: body.eyes_of_head,
        head: head.map(|(_, id)| id),
        drawn_head: head.map(|(_, id)| id),
        head_parts: drawn.map(|drawn| drawn.parts).unwrap_or_default(),
        head_skin,
        tint: Vec3::ONE,
    }
}

/// A head's entities, as [`spawn_head`] spawned them.
struct DrawnHead {
    /// Each entity, and whether it is skinned under the root.
    parts: Vec<(Entity, bool)>,
    /// The skin that carries the face's shapes.
    face: Option<Entity>,
    /// The lashes.
    lashes: Option<Entity>,
    /// The other parts with shapes, and the names of their shapes.
    shaped: Vec<(Entity, Vec<String>)>,
    /// The cuts of hair, and when each is shown.
    shown: Vec<(Entity, Shown)>,
}

/// Spawns `head` on a person under `root`: its skin drawn in `skin`, and its face's parts
/// and hair in their own materials.
fn spawn_head(
    commands: &mut Commands,
    head: &HeadAsset,
    skin: Option<&AnyMaterial>,
    root: Entity,
    (joints, inverse_bindposes): (&[Entity], &Handle<SkinnedMeshInverseBindposes>),
    leveled: bool,
) -> DrawnHead {
    let mut drawn = DrawnHead {
        parts: Vec::new(),
        face: None,
        lashes: None,
        shaped: Vec::new(),
        shown: Vec::new(),
    };
    let skins = head.skin.iter().filter_map(|(part, mesh, triangles)| {
        skin.map(|material| (part, mesh, *triangles, material, &[][..]))
    });
    let parts = head.parts.iter().map(|drawable| {
        (
            &drawable.part,
            &drawable.mesh,
            drawable.triangles,
            &drawable.material,
            &drawable.shapes[..],
        )
    });
    for (part, mesh, triangles, material, shapes) in skins.chain(parts) {
        let entity = spawn_part(
            commands,
            (part, mesh, triangles),
            material,
            root,
            joints,
            inverse_bindposes,
            leveled,
        );
        match part.role {
            PartRole::Body => drawn.face = Some(entity),
            PartRole::Lashes => drawn.lashes = Some(entity),
            PartRole::Other if part.morph_weights > 0 && !shapes.is_empty() => {
                drawn.shaped.push((entity, shapes.to_vec()));
            }
            PartRole::Other => {}
        }
        if part.shown != Shown::Always {
            drawn.shown.push((entity, part.shown));
        }
        drawn
            .parts
            .push((entity, part.attach == CookedAttach::Skin));
    }
    drawn
}

/// What `worn` covers of the body and the cut of hair it asks for, of the garments that
/// fit `fit`.
fn covered_by(
    worn: impl Iterator<Item = AssetId<GarmentAsset>>,
    garments: &Assets<GarmentAsset>,
    fit: u64,
) -> (BodyRegionMask, HairClipMode) {
    let mut covers = BodyRegionMask::NONE;
    let mut hair = HairClipMode::Full;
    for garment in worn.filter_map(|id| garments.get(id)) {
        if garment.fits() == fit {
            covers = covers.union(garment.covers());
            hair = hair.combine(garment.hair());
        }
    }
    (covers, hair)
}

/// Changes the head each spawned person is drawn with to the one their [`CloseUp`] asks
/// for, once it has loaded, and back to their own once it is taken off.
#[allow(
    clippy::too_many_arguments,
    reason = "a system: the stores a head swap reads and the ones it may add a skin to"
)]
pub(crate) fn swap_heads(
    mut commands: Commands,
    mut people: Query<
        (Entity, &mut Wearing, &mut AshlarPerson, Option<&CloseUp>),
        With<PersonSpawned>,
    >,
    heads: Res<Assets<HeadAsset>>,
    garments: Res<Assets<GarmentAsset>>,
    mut skins: ResMut<Assets<SkinMaterial>>,
    mut head_skins: ResMut<HeadSkins>,
    mut refused: Local<Vec<AssetId<HeadAsset>>>,
    server: Res<AssetServer>,
) {
    for (root, mut wearing, mut person, close) in &mut people {
        let close = close.map(|close| close.0.id()).filter(|id| {
            let Some(head) = heads.get(*id) else {
                return false;
            };
            let fits = head.fits() == wearing.fit;
            if !fits && !refused.contains(id) {
                warn!("a close-up head cut for another body was not put on");
                refused.push(*id);
            }
            fits
        });
        let wanted = close.or(wearing.head);
        if wanted == wearing.drawn_head {
            continue;
        }
        let Some(head) = wanted.and_then(|id| heads.get(id)) else {
            continue;
        };
        let old: Vec<Entity> = wearing
            .head_parts
            .drain(..)
            .map(|(entity, _)| entity)
            .collect();
        for entity in &old {
            commands.entity(*entity).try_despawn();
        }
        wearing.shown.retain(|(entity, _)| !old.contains(entity));
        let face_skin = head_skin_in(
            wearing.head_skin.as_ref(),
            head,
            (&mut skins, &server),
            &mut head_skins,
        );
        let drawn = spawn_head(
            &mut commands,
            head,
            face_skin.as_ref().or(wearing.head_skin.as_ref()),
            root,
            (&wearing.joints, &wearing.inverse_bindposes),
            wearing.levels.is_some(),
        );
        let (covers, hair) = covered_by(
            wearing.worn.iter().map(|(id, _)| *id),
            &garments,
            wearing.fit,
        );
        let cut = hair_cut(
            wearing
                .shown
                .iter()
                .chain(&drawn.shown)
                .filter_map(|(_, shown)| match shown {
                    Shown::Hair(clip) => Some(*clip),
                    _ => None,
                }),
            hair,
        );
        for &(entity, shown) in &drawn.shown {
            commands
                .entity(entity)
                .insert(if shows(shown, covers, cut) {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                });
        }
        person.body_entity = drawn.face.unwrap_or(root);
        person.eyelash_entity = drawn.lashes;
        person.morph_names.clone_from(&head.morph_names);
        person.shaped_parts.clone_from(&drawn.shaped);
        person
            .shaped_parts
            .extend(wearing.worn_shaped.iter().cloned());
        wearing.shown.extend(drawn.shown.iter().copied());
        wearing.head_parts = drawn.parts;
        wearing.drawn_head = wanted;
        if wearing.eyes_of_head {
            match head.eye_shapes {
                Some(eyes) => commands.entity(root).insert(eyes),
                None => commands.entity(root).remove::<crate::EyeShapes>(),
            };
        }
    }
}

/// The meshes of the mid level, the far level and the far level with no shadow, under
/// `root`, skinned to `joints` and drawn in `distant`, with nothing to draw until the
/// person is dressed.
fn spawn_levels(
    commands: &mut Commands,
    body: &BodyAsset,
    joints: &[Entity],
    distant: &AnyMaterial,
    root: Entity,
) -> [Entity; 3] {
    ["far:mid", "far:far", "far:faint"].map(|name| {
        let mut entity = commands.spawn((
            Name::new(name),
            Transform::IDENTITY,
            Visibility::default(),
            DynamicSkinnedMeshBounds,
            SkinnedMesh {
                inverse_bindposes: body.inverse_bindposes.clone(),
                joints: joints.to_vec(),
            },
        ));
        distant.insert(&mut entity);
        entity.insert(PartMaterial(distant.id()));
        if name == "far:faint" {
            entity.insert(NotShadowCaster);
        }
        let entity = entity.id();
        commands.entity(root).add_child(entity);
        entity
    })
}

/// The skeleton, as children of `root`: the bones in order, and each by its name.
fn spawn_bones(
    commands: &mut Commands,
    body: &BodyAsset,
    root: Entity,
) -> (Vec<Entity>, BTreeMap<String, Entity>) {
    let mut joints = Vec::with_capacity(body.bones.len());
    let mut bone_entities = BTreeMap::new();
    let moves = motion_bone(&body.bones);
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
                    name: known_name(bone, moves == Some(index)),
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

/// The body's sockets, each hung from its bone with a [`PersonSocket`]: the standard ones
/// by their [`SocketId`], for [`AshlarPerson::socket_entities`].
fn spawn_sockets(
    commands: &mut Commands,
    body: &BodyAsset,
    joints: &[Entity],
) -> BTreeMap<SocketId, Entity> {
    let mut socket_entities = BTreeMap::new();
    for socket in &body.sockets {
        let entity = commands
            .spawn((
                Name::new(socket.name.clone()),
                PersonSocket(socket.name.clone()),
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
        if let Some(id) = socket.id {
            socket_entities.insert(id, entity);
        }
    }
    socket_entities
}

/// On each socket of a spawned person, standard or the pack's own: its name, such as
/// `socket_hand_grip_r` or `socket_tail_tip`. A socket hangs from its bone, so what is
/// put under it rides it.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PersonSocket(pub String);

impl PersonSocket {
    /// Whether this is the socket a village or a game calls `name`, with or without the
    /// `socket_` its name starts with.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        self.0 == name || self.0.strip_prefix("socket_") == Some(name)
    }
}

/// The socket of `person` called `name`, standard or the pack's own, by [`PersonSocket::is`].
pub fn socket_named(
    person: Entity,
    name: &str,
    children: &Query<&Children>,
    sockets: &Query<&PersonSocket>,
) -> Option<Entity> {
    children
        .iter_descendants(person)
        .find(|&entity| sockets.get(entity).is_ok_and(|socket| socket.is(name)))
}

/// The name the animation knows a bone by: the one its pack's role for it gives, or the
/// one its own name does. The bone a clip's pelvis offset moves is the pelvis.
fn known_name(bone: &CookedBone, moves: bool) -> &'static str {
    if moves {
        return "pelvis";
    }
    match &bone.role {
        Some(BoneRole::Pelvis) => "pelvis",
        Some(BoneRole::Spine(0)) => "spine_01",
        Some(BoneRole::Spine(1)) => "spine_02",
        Some(BoneRole::Spine(2)) => "spine_03",
        Some(BoneRole::Neck(0)) => "neck_01",
        Some(BoneRole::Head) => "head",
        Some(BoneRole::Jaw) => "jaw",
        Some(BoneRole::EyeLeft) => "eye_l",
        Some(BoneRole::EyeRight) => "eye_r",
        Some(BoneRole::ClavicleLeft) => "clavicle_l",
        Some(BoneRole::ClavicleRight) => "clavicle_r",
        Some(BoneRole::UpperArmLeft) => "upperarm_l",
        Some(BoneRole::UpperArmRight) => "upperarm_r",
        Some(BoneRole::LowerArmLeft) => "lowerarm_l",
        Some(BoneRole::LowerArmRight) => "lowerarm_r",
        Some(BoneRole::HandLeft) => "hand_l",
        Some(BoneRole::HandRight) => "hand_r",
        Some(BoneRole::ThighLeft) => "thigh_l",
        Some(BoneRole::ThighRight) => "thigh_r",
        Some(BoneRole::CalfLeft) => "calf_l",
        Some(BoneRole::CalfRight) => "calf_r",
        Some(BoneRole::FootLeft) => "foot_l",
        Some(BoneRole::FootRight) => "foot_r",
        _ => match known_bone_name(&bone.name) {
            // Only the bone the offset moves is the pelvis.
            "pelvis" => "other",
            known => known,
        },
    }
}

/// Spawns one part of a body, a head or a garment, drawn in `material`: skinned under
/// `root`, or hung from its bone.
#[allow(
    clippy::too_many_arguments,
    reason = "the part, what it is drawn in and what it is skinned to"
)]
fn spawn_part(
    commands: &mut Commands,
    (part, mesh, triangles): (&CookedPart, &Handle<Mesh>, u32),
    material: &AnyMaterial,
    root: Entity,
    joints: &[Entity],
    inverse_bindposes: &Handle<SkinnedMeshInverseBindposes>,
    leveled: bool,
) -> Entity {
    // The cards of hair grown here are drawn over the merged mesh at the mid level, whose
    // hair is only its volume. Hair made elsewhere has its cards in the merged mesh.
    let grown_cards = [
        ashlar_people::cooked::part_names::HAIR_CARDS,
        ashlar_people::cooked::part_names::BEARD_CARDS,
    ]
    .iter()
    .any(|cards| part.name.starts_with(cards));
    let to = if !leveled {
        PersonLevel::Far
    } else if grown_cards {
        PersonLevel::Mid
    } else {
        PersonLevel::Street
    };
    let mut entity = commands.spawn((
        Name::new(part.name.clone()),
        Mesh3d(mesh.clone()),
        PersonPart {
            triangles,
            levels: PartLevels::Near {
                to,
                reach: part.visible_to,
            },
        },
    ));
    material.insert(&mut entity);
    entity.insert(PartMaterial(material.id()));
    if !part.casts_shadows {
        entity.insert(NotShadowCaster);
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
                DynamicSkinnedMeshBounds,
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
