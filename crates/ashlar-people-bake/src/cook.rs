//! Cooking people: making them once, in a world nobody draws, and writing down what was made.
//!
//! [`PeopleWorkshop::spawn`] already knows how a person is put together: which mesh gets
//! which material, which maps a material reads, what is skinned and what hangs from a
//! bone. Cooking does not repeat any of that. It runs the same spawn into an empty world
//! and reads the result back, entity by entity and asset by asset. A change to how a
//! person is spawned is a change to the cooked files with no second place to make it.
//!
//! A body is cooked bare, so nothing is cut from its skin, and the skin is then cut into
//! pieces by region for a game to hide what a garment covers. Garments are cooked on the
//! same body, dressed in the whole wardrobe so each is cut in the company it will be
//! worn in, and read back a slot at a time.

use std::collections::{BTreeMap, HashMap};

use ashlar_people::{
    BodyRegion, BodyRegionMask, CharacterSpec, EvalError, HairClipMode,
    cooked::{
        CookedAlpha, CookedAttach, CookedBody, CookedBone, CookedDrawn, CookedGarment, CookedImage,
        CookedMaterial, CookedMesh, CookedMorph, CookedPart, CookedSocket, CookedStandard,
        MapEncoding, MaterialKind, PartRole, Shown,
    },
};
use ashlar_people_anim::{Motion, Retarget, retarget};
use ashlar_people_bevy::{
    AshlarPerson, BoneRestPose, ClothMaterial, EyeMaterial, HairMaterial, PersonRig, SkinMaterial,
    ThinShadows, casts_thin_shadow, cooked_clip,
};
use ashlar_people_skin::HairStyle;
use ashlar_people_wardrobe::{EquippedCharacter, WardrobeSpec};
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

use crate::{
    CharacterMaterialStores, PeopleWorkshop, SimulatedCloth, SpawnedCharacter, workshop::Head,
};

/// Why a person was not cooked.
#[derive(Debug, Error)]
pub enum CookError {
    /// The body or the clothes could not be made from the recipe.
    #[error("the person was not made: {0}")]
    Make(#[from] EvalError),
    /// Something the spawn made is not something a cooked file can hold.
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

/// The names of the parts that are the hair, cut one way for each way headgear clips it.
const HAIR_PARTS: [&str; 2] = ["human_hair", "human_hair_cards"];

/// The pieces the skin of a cooked body is cut into, each named by what it is called and
/// the regions in it. Each is a set of regions a garment of the wardrobe hides together;
/// the rest of the skin, the head, the neck, the chest and the hands among it, is one
/// piece more, the body proper, which carries the face's shapes.
const SKIN_PIECES: [(&str, BodyRegionMask); 5] = [
    (
        "human_body_waist",
        BodyRegionMask(BodyRegion::Abdomen.bit().0 | BodyRegion::LowerBack.bit().0),
    ),
    (
        "human_body_hips",
        BodyRegionMask(BodyRegionMask::UPPER_LEGS.0 | BodyRegion::Pelvis.bit().0),
    ),
    ("human_body_shins", BodyRegionMask::LOWER_LEGS),
    ("human_body_feet", BodyRegion::Feet.bit()),
    ("human_body_arms", BodyRegionMask::UPPER_ARMS),
];

impl PeopleWorkshop {
    /// Makes the body a recipe describes, bare, and returns it cooked: its skin cut into
    /// pieces by region, its hair cut once for each of `clips` and once uncut, and each
    /// take retargeted onto its skeleton as a clip.
    ///
    /// # Errors
    ///
    /// A [`CookError`] when the recipe does not evaluate.
    pub fn cook_body(
        &self,
        spec: &CharacterSpec,
        hair: HairStyle,
        clips: &[HairClipMode],
        takes: &[(Retarget, &Motion)],
    ) -> Result<CookedBody, CookError> {
        let equipped = self.dress(spec, &bare())?;
        let maps = self.maps(&equipped);
        let mut head = Head {
            maps: &maps,
            hair,
            clip: HairClipMode::Full,
        };
        let (world, spawned) = self.make(&equipped, Some(&head));
        let mut body = capture(&world, &spawned)?;
        cut_skin(&mut body.drawn, &equipped.character.body_regions)?;
        mark_hair(&mut body.drawn, HairClipMode::Full);

        let mut clips = clips.to_vec();
        clips.sort_unstable();
        clips.dedup();
        for clip in clips {
            if clip == HairClipMode::Full {
                continue;
            }
            head.clip = clip;
            let (world, spawned) = self.make(&equipped, Some(&head));
            let mut cut = capture(&world, &spawned)?
                .drawn
                .only(|part| HAIR_PARTS.contains(&part.name.as_str()));
            mark_hair(&mut cut, clip);
            body.drawn.append(cut);
        }

        self.near_parts(&mut body.drawn);
        if let Some(rig) = world.get::<PersonRig>(spawned.root) {
            for (how, motion) in takes {
                if let Some(clip) = retarget(motion, &rig.0, how) {
                    body.clips.push(cooked_clip(&clip));
                }
            }
        }
        Ok(body)
    }

    /// Makes what `wardrobe` puts on the body `spec` describes and returns it cooked, a
    /// garment for each slot that put something on. Each is cut in the company of the
    /// whole wardrobe, and fits the body [`Self::cook_body`] makes of the same `spec`.
    ///
    /// # Errors
    ///
    /// A [`CookError`] when the recipe does not evaluate, or when the workshop's detail
    /// asks for something a cooked file does not hold, which today is simulated cloth.
    pub fn cook_garments(
        &self,
        spec: &CharacterSpec,
        wardrobe: &WardrobeSpec,
    ) -> Result<Vec<CookedGarment>, CookError> {
        let equipped = self.dress(spec, wardrobe)?;
        let (world, spawned) = self.make(&equipped, None);
        let mut dressed = capture(&world, &spawned)?;
        self.near_parts(&mut dressed.drawn);
        let slots = slots_of(&equipped)?;
        let fits = dressed.fit();
        let bones = u16::try_from(dressed.bones.len()).unwrap_or(u16::MAX);
        let mut garments = Vec::new();
        for worn in &equipped.worn {
            let drawn = dressed
                .drawn
                .only(|part| slots.get(part.name.as_str()) == Some(&worn.slot));
            if drawn.parts.is_empty() {
                continue;
            }
            garments.push(CookedGarment {
                slot: format!("{:?}", worn.slot).to_lowercase(),
                fits,
                bones,
                covers: worn.covers,
                hair: worn.hair,
                drawn,
            });
        }
        Ok(garments)
    }

    /// The parts the detail draws only near, marked so.
    fn near_parts(&self, drawn: &mut CookedDrawn) {
        if self.detail().near_parts {
            for part in &mut drawn.parts {
                part.visible_to = near_only(&part.name);
            }
        }
    }

    /// Spawns a dressed body into a world of its own, with the asset stores as resources.
    fn make(
        &self,
        equipped: &EquippedCharacter,
        head: Option<&Head<'_>>,
    ) -> (World, SpawnedCharacter) {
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
            self.spawn_dressed(
                &mut commands,
                &mut stores,
                equipped,
                head,
                Transform::IDENTITY,
            )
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
        (world, spawned)
    }
}

/// A wardrobe with nothing in any slot.
fn bare() -> WardrobeSpec {
    WardrobeSpec {
        torso: ashlar_people_wardrobe::TorsoStyle::None,
        legs: ashlar_people_wardrobe::LegStyle::None,
        belt: ashlar_people_wardrobe::BeltStyle::None,
        footwear: ashlar_people_wardrobe::FootwearStyle::None,
        cloak: ashlar_people_wardrobe::CloakStyle::None,
        armor: ashlar_people_wardrobe::ArmorStyle::None,
        pouch: None,
        hat: None,
        custom_slots: BTreeMap::new(),
        ..WardrobeSpec::default()
    }
}

/// The slot each piece of a dressed body's equipment came from, by the piece's name.
fn slots_of(
    equipped: &EquippedCharacter,
) -> Result<HashMap<&str, ashlar_people_wardrobe::EquipmentSlot>, CookError> {
    let mut slots = HashMap::new();
    for (mesh, slot) in equipped
        .skinned_equipment
        .iter()
        .zip(&equipped.equipment_slots)
    {
        let Some(slot) = *slot else {
            return Err(refuse(&mesh.name, "it is from a loadout, not from a slot"));
        };
        if slots
            .insert(mesh.name.as_str(), slot)
            .is_some_and(|was| was != slot)
        {
            return Err(refuse(&mesh.name, "two slots make a piece of this name"));
        }
    }
    Ok(slots)
}

/// Marks the hair among `drawn` as cut for `clip`.
fn mark_hair(drawn: &mut CookedDrawn, clip: HairClipMode) {
    for part in &mut drawn.parts {
        if HAIR_PARTS.contains(&part.name.as_str()) {
            part.shown = Shown::Hair(clip);
        }
    }
}

/// Cuts the skin among `drawn` into [`SKIN_PIECES`] and the body proper. `regions` is the
/// region of each of the skin's triangles. A piece with no triangles is left out.
///
/// The pieces share the skin's material, and each vertex keeps the normal and tangent it
/// had in the whole skin, so there is no seam where two meet. Only the body proper keeps
/// the face's shapes.
fn cut_skin(drawn: &mut CookedDrawn, regions: &[BodyRegion]) -> Result<(), CookError> {
    let Some(at) = drawn
        .parts
        .iter()
        .position(|part| part.role == PartRole::Body)
    else {
        return Err(refuse("human_body", "the body has no skin"));
    };
    let skin = drawn.parts[at].clone();
    let whole = drawn.meshes[skin.mesh as usize].clone();
    if regions.len() * 3 != whole.indices.len() {
        return Err(refuse(
            &skin.name,
            format!(
                "it has {} triangles and {} regions",
                whole.indices.len() / 3,
                regions.len()
            ),
        ));
    }
    let cut_off = SKIN_PIECES
        .iter()
        .fold(BodyRegionMask::NONE, |all, (_, mask)| all.union(*mask));
    let proper = BodyRegionMask(((1 << 24) - 1) & !cut_off.0);
    let mut cuts = vec![(skin.name.clone(), proper)];
    cuts.extend(
        SKIN_PIECES
            .iter()
            .map(|(name, mask)| ((*name).to_owned(), *mask)),
    );
    let mut pieces = Vec::new();
    for (index, (name, mask)) in cuts.into_iter().enumerate() {
        let triangles: Vec<[u32; 3]> = whole
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .zip(regions)
            .filter(|(_, region)| mask.contains(**region))
            .map(|(triangle, _)| *triangle)
            .collect();
        if triangles.is_empty() {
            continue;
        }
        let proper = index == 0;
        let mesh = piece_of(&whole, &triangles, proper);
        let mut part = skin.clone();
        part.name = name;
        part.shown = Shown::Uncovered(mask);
        if !proper {
            part.role = PartRole::Other;
            part.morph_weights = 0;
        }
        pieces.push((part, mesh));
    }
    drawn.parts.remove(at);
    for (offset, (mut part, mesh)) in pieces.into_iter().enumerate() {
        part.mesh = if offset == 0 {
            drawn.meshes[skin.mesh as usize] = mesh;
            skin.mesh
        } else {
            drawn.meshes.push(mesh);
            u32::try_from(drawn.meshes.len() - 1).unwrap_or(u32::MAX)
        };
        drawn.parts.insert(at + offset, part);
    }
    Ok(())
}

/// The vertices `triangles` use, in the order they are first used, and the triangles
/// over them; with the face's shapes when `shapes`.
fn piece_of(whole: &CookedMesh, triangles: &[[u32; 3]], shapes: bool) -> CookedMesh {
    let mut new_of = vec![u32::MAX; whole.positions.len()];
    let mut old = Vec::new();
    let mut indices = Vec::with_capacity(triangles.len() * 3);
    for &vertex in triangles.iter().flatten() {
        let slot = &mut new_of[vertex as usize];
        if *slot == u32::MAX {
            *slot = u32::try_from(old.len()).unwrap_or(u32::MAX);
            old.push(vertex as usize);
        }
        indices.push(*slot);
    }
    let pick = |values: &[[f32; 3]]| -> Vec<[f32; 3]> {
        if values.is_empty() {
            Vec::new()
        } else {
            old.iter().map(|&i| values[i]).collect()
        }
    };
    let pick4 = |values: &[[f32; 4]]| -> Vec<[f32; 4]> {
        if values.is_empty() {
            Vec::new()
        } else {
            old.iter().map(|&i| values[i]).collect()
        }
    };
    CookedMesh {
        positions: pick(&whole.positions),
        normals: pick(&whole.normals),
        tangents: pick4(&whole.tangents),
        uvs: if whole.uvs.is_empty() {
            Vec::new()
        } else {
            old.iter().map(|&i| whole.uvs[i]).collect()
        },
        colors: pick4(&whole.colors),
        joint_indices: if whole.joint_indices.is_empty() {
            Vec::new()
        } else {
            old.iter().map(|&i| whole.joint_indices[i]).collect()
        },
        joint_weights: pick4(&whole.joint_weights),
        indices,
        morphs: if shapes {
            whole
                .morphs
                .iter()
                .map(|morph| CookedMorph {
                    name: morph.name.clone(),
                    positions: pick(&morph.positions),
                    normals: pick(&morph.normals),
                })
                .collect()
        } else {
            Vec::new()
        },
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
    person: CookedDrawn,
    meshes: HashMap<AssetId<Mesh>, u32>,
    images: HashMap<AssetId<Image>, u32>,
    materials: HashMap<UntypedAssetId, u32>,
}

fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// Reads a spawned person back out of `world`, with what they wear as parts of their body
/// and no clips.
///
/// # Errors
///
/// A [`CookError`] naming the first part that a cooked file cannot hold.
pub fn capture(world: &World, spawned: &SpawnedCharacter) -> Result<CookedBody, CookError> {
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
            shown: Shown::Always,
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

    Ok(CookedBody {
        bones,
        inverse_bindposes,
        sockets,
        drawn: capture.person,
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
    use ashlar_people::{
        build_synthetic_pack,
        cooked::{CookedBody, CookedGarment},
        generate_character,
    };
    use ashlar_people_bevy::standard_of;
    use ashlar_people_wardrobe::{CloakStyle, OutfitPreset};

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

    fn body(clips: &[HairClipMode]) -> CookedBody {
        workshop()
            .cook_body(&CharacterSpec::default(), HairStyle::default(), clips, &[])
            .expect("the default body cooks")
    }

    fn garments(wardrobe: &WardrobeSpec) -> Vec<CookedGarment> {
        workshop()
            .cook_garments(&CharacterSpec::default(), wardrobe)
            .expect("the wardrobe cooks")
    }

    fn triangles(drawn: &CookedDrawn, part: &CookedPart) -> usize {
        drawn.meshes[part.mesh as usize].indices.len() / 3
    }

    #[test]
    fn a_cooked_body_has_its_whole_skin_in_pieces_and_its_hair_cut_each_way() {
        let body = body(&[HairClipMode::UnderBrim, HairClipMode::Full]);
        body.check().expect("every index points at something");
        assert!(body.bones.len() > 20, "{} bones", body.bones.len());
        assert_eq!(body.inverse_bindposes.len(), body.bones.len());
        let drawn = &body.drawn;
        let proper: Vec<&CookedPart> = drawn
            .parts
            .iter()
            .filter(|part| part.role == PartRole::Body)
            .collect();
        assert_eq!(proper.len(), 1, "one piece carries the face's shapes");
        assert_eq!(proper[0].name, "human_body");
        assert!(matches!(
            drawn.materials[proper[0].material as usize].kind,
            MaterialKind::Skin { .. }
        ));
        let skin: Vec<&CookedPart> = drawn
            .parts
            .iter()
            .filter(|part| matches!(part.shown, Shown::Uncovered(_)))
            .collect();
        assert_eq!(
            skin.len(),
            1 + SKIN_PIECES.len(),
            "the synthetic body has every region"
        );
        assert!(skin.iter().all(|part| part.material == proper[0].material));
        let whole = generate_character(
            &build_synthetic_pack(),
            &CharacterSpec::default(),
            BodyRegionMask::NONE,
        )
        .expect("the bare body");
        assert_eq!(
            skin.iter()
                .map(|part| triangles(drawn, part))
                .sum::<usize>(),
            whole.body_mesh.indices.len() / 3,
            "every triangle of the skin is in one piece"
        );
        for piece in skin.iter().filter(|part| part.role != PartRole::Body) {
            let mesh = &drawn.meshes[piece.mesh as usize];
            assert!(mesh.morphs.is_empty(), "{}", piece.name);
            assert_eq!(piece.morph_weights, 0);
            assert_eq!(mesh.joint_indices.len(), mesh.positions.len());
        }
        let cuts: Vec<HairClipMode> = drawn
            .parts
            .iter()
            .filter_map(|part| match part.shown {
                Shown::Hair(clip) => Some(clip),
                _ => None,
            })
            .collect();
        assert!(cuts.contains(&HairClipMode::Full), "{cuts:?}");
        assert!(cuts.contains(&HairClipMode::UnderBrim), "{cuts:?}");
        for part in &drawn.parts {
            assert_eq!(part.visible_to, near_only(&part.name), "{}", part.name);
        }
        assert!(
            drawn.parts.iter().any(|part| !part.casts_shadows),
            "street detail leaves the small parts out of the shadow passes"
        );
    }

    #[test]
    fn a_wardrobe_cooks_to_a_garment_a_slot_that_fits_the_body_and_covers_what_it_did() {
        let wardrobe = OutfitPreset::Gambeson.build();
        let garments = garments(&wardrobe);
        let fit = body(&[]).fit();
        let slots: Vec<&str> = garments.iter().map(|g| g.slot.as_str()).collect();
        assert_eq!(slots, ["legs", "torso", "footwear", "belt"]);
        let mut covered = BodyRegionMask::NONE;
        for garment in &garments {
            garment.check().expect("every index points at something");
            assert_eq!(garment.fits, fit, "{} fits the bare body", garment.slot);
            assert_ne!(garment.drawn.parts.len(), 0);
            assert!(garment.drawn.parts.iter().all(|p| p.shown == Shown::Always));
            assert!(
                garment
                    .drawn
                    .parts
                    .iter()
                    .all(|p| p.role == PartRole::Other && !HAIR_PARTS.contains(&p.name.as_str()))
            );
            covered = covered.union(garment.covers);
        }
        let equipped = workshop()
            .dress(&CharacterSpec::default(), &wardrobe)
            .expect("dressed");
        assert_eq!(covered, equipped.character.hidden_regions);
        let worn: usize = garments.iter().map(|g| g.drawn.parts.len()).sum();
        assert_eq!(
            worn,
            equipped.skinned_equipment.len(),
            "each piece is in one garment"
        );
    }

    #[test]
    fn a_cloak_put_over_a_wardrobe_changes_only_the_coat_it_lies_on() {
        let base = OutfitPreset::Gambeson.build();
        let cloaked = WardrobeSpec {
            cloak: CloakStyle::RangerCloak,
            ..base.clone()
        };
        let under = garments(&base);
        let over = garments(&cloaked);
        assert_eq!(over.len(), under.len() + 1);
        for garment in &under {
            let same = over
                .iter()
                .find(|other| other.slot == garment.slot)
                .expect("the slot is still filled");
            if garment.slot == "torso" {
                // The coat's folds lie flat where the cloak lies on them.
                assert_ne!(same, garment);
                assert_eq!(same.covers, garment.covers);
            } else {
                assert_eq!(same, garment, "{} changed under the cloak", garment.slot);
            }
        }
        assert!(over.iter().any(|g| g.slot == "cloak"));
    }

    #[test]
    fn cooked_files_survive_being_written() {
        let body = body(&[]);
        let bytes = body.to_bytes().expect("it encodes");
        assert_eq!(CookedBody::from_bytes(&bytes).expect("it decodes"), body);
        for garment in garments(&OutfitPreset::Commoner.build()) {
            let bytes = garment.to_bytes().expect("it encodes");
            assert_eq!(
                CookedGarment::from_bytes(&bytes).expect("it decodes"),
                garment
            );
        }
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
            .cook_garments(&CharacterSpec::default(), &WardrobeSpec::default())
            .expect_err("a ranger's skirt is simulated");
        assert!(error.to_string().contains("simulated cloth"), "{error}");
    }

    /// The standard material with everything a cooked one does not carry by handle taken
    /// out, and its colours in the one form the file holds.
    fn bare_material(mut material: StandardMaterial) -> StandardMaterial {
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
        let workshop = workshop();
        let equipped = workshop
            .dress(&CharacterSpec::default(), &WardrobeSpec::default())
            .expect("the default person is dressed");
        let maps = workshop.maps(&equipped);
        let head = Head {
            maps: &maps,
            hair: HairStyle::default(),
            clip: equipped.hair_clip_mode,
        };
        let (world, _) = workshop.make(&equipped, Some(&head));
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
            let back = bare_material(standard_of(&cooked, &[]));
            assert_eq!(
                format!("{back:?}"),
                format!("{:?}", bare_material(material))
            );
        }
    }
}
