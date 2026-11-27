//! Cooking people: making them once, in a world nobody draws, and writing down what was made.
//!
//! [`PeopleWorkshop::spawn`] already knows how a person is put together: which mesh gets
//! which material, which maps a material reads, what is skinned and what hangs from a
//! bone. Cooking does not repeat any of that. It runs the same spawn into an empty world
//! and reads the result back, entity by entity and asset by asset. A change to how a
//! person is spawned is a change to the cooked files with no second place to make it.
//!
//! A body is cooked bare, so nothing is cut from its skin, and the skin is then cut into
//! pieces by region for a game to hide what a garment covers. The head and the neck are
//! one of those pieces, and go to the head with the face's parts and the hair; a head is
//! cooked for each person on a body, with that person's head put on it. Garments are
//! cooked on the same body, dressed in the whole wardrobe so each is cut in the company
//! it will be worn in, and read back a slot at a time.

use std::collections::{BTreeMap, HashMap, HashSet};

use ashlar_people::{
    AppearanceSpec, BodyRegion, BodyRegionMask, CharacterSpec, EvalError, HairClipMode,
    cooked::{
        CookedAlpha, CookedAttach, CookedBody, CookedBone, CookedDrawn, CookedGarment, CookedHead,
        CookedImage, CookedMaterial, CookedMesh, CookedMorph, CookedPart, CookedSocket,
        CookedStandard, MapEncoding, MaterialKind, PartRole, Shown,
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
    CharacterMaterialStores, PeopleWorkshop, SimulatedCloth, SpawnedCharacter,
    distant::{hair_as_cards, part_pieces, skin_pieces},
    workshop::Head,
};

/// Every region of the skin.
const ALL_REGIONS: u32 = (1 << 24) - 1;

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

/// The name of the piece of skin that is the head and the neck, which carries the face's
/// shapes and goes to the head.
const HEAD_PIECE: &str = "human_head";

/// The pieces the skin of a cooked body is cut into, each named by what it is called and
/// the regions in it. The first is the head and the neck. The others are each a set of
/// regions a garment of the wardrobe hides together; the rest of the skin, the chest and
/// the hands among it, is one piece more, the body proper.
const SKIN_PIECES: [(&str, BodyRegionMask); 7] = [
    (HEAD_PIECE, BodyRegionMask::HEAD_AND_NECK),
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
    // The shoulders are a piece of their own: a garment with a wide neck shows the tops
    // of them while its sleeves cover the upper arms, and hidden with the arms the
    // garment's inside would show where they should be.
    (
        "human_body_shoulders",
        BodyRegionMask(BodyRegion::ShoulderL.bit().0 | BodyRegion::ShoulderR.bit().0),
    ),
    (
        "human_body_arms",
        BodyRegionMask(BodyRegion::UpperArmL.bit().0 | BodyRegion::UpperArmR.bit().0),
    ),
];

impl PeopleWorkshop {
    /// Makes the body a recipe describes, bare, and returns it cooked: its skin below the
    /// neck cut into pieces by region, and each take retargeted onto its skeleton as a
    /// clip. Its head is cooked by [`Self::cook_head`].
    ///
    /// # Errors
    ///
    /// A [`CookError`] when the recipe does not evaluate.
    pub fn cook_body(
        &self,
        spec: &CharacterSpec,
        takes: &[(Retarget, &Motion)],
    ) -> Result<CookedBody, CookError> {
        let equipped = self.dress(spec, &bare())?;
        let maps = self.maps(&equipped);
        let head = Head {
            maps: &maps,
            hair: HairStyle::Bald,
            clip: HairClipMode::Full,
        };
        let (world, spawned) = self.make(&equipped, Some(&head));
        let mut body = capture(&world, &spawned)?;
        if self.detail().distant {
            body.distant = skin_pieces(
                &body.drawn,
                &body.inverse_bindposes,
                &equipped.character.body_regions,
                BodyRegionMask(ALL_REGIONS & !BodyRegionMask::HEAD_AND_NECK.0),
            );
        }
        cut_skin(&mut body.drawn, &equipped.character.body_regions)?;
        body.drawn = body
            .drawn
            .only(|part| matches!(part.shown, Shown::Uncovered(_)) && part.name != HEAD_PIECE);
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

    /// Makes the head of the person `head` describes on the body `body` describes, and
    /// returns it cooked: the skin of the head and the neck with the face's shapes, the
    /// eyes, the lashes, the brows, the teeth and the beard, and the hair `hair` uncut and
    /// cut once for each of `clips`. It fits the body [`Self::cook_body`] makes of `body`.
    ///
    /// With `head` the same as `body` it is that body's own head. With another person it
    /// is theirs, put where the body's head is and giving way down the neck to the body's
    /// own, as [`ashlar_people::generate_character_with_head`] puts it. The skin is drawn
    /// with the body's maps, in the colour of `head`'s skin over the colour of `body`'s;
    /// at a detail with [`crate::PeopleDetail::head_maps`] the head keeps its own colour
    /// map, and the body's normal and roughness maps serve it.
    ///
    /// # Errors
    ///
    /// A [`CookError`] when the recipe does not evaluate.
    pub fn cook_head(
        &self,
        body: &CharacterSpec,
        head: &CharacterSpec,
        hair: HairStyle,
        clips: &[HairClipMode],
    ) -> Result<CookedHead, CookError> {
        let equipped = self.bare_with_head(body, head, &bare())?;
        let maps = self.maps(&equipped);
        let mut cut = Head {
            maps: &maps,
            hair,
            clip: HairClipMode::Full,
        };
        let (world, spawned) = self.make(&equipped, Some(&cut));
        let mut whole = capture(&world, &spawned)?;
        let distant = self.detail().distant;
        let ibp = whole.inverse_bindposes.clone();
        // The head's maps are its person's own, so its skin is coloured as theirs already
        // and is not drawn in their colouring again.
        let mut far = if distant {
            skin_pieces(
                &whole.drawn,
                &ibp,
                &equipped.character.body_regions,
                BodyRegionMask::HEAD_AND_NECK,
            )
        } else {
            Vec::new()
        };
        for piece in &mut far {
            piece.skin = false;
        }
        cut_skin(&mut whole.drawn, &equipped.character.body_regions)?;
        mark_hair(&mut whole.drawn, HairClipMode::Full);
        if distant {
            far.extend(part_pieces(&whole.drawn, &ibp, |_| true, false));
        }
        let tint = skin_tint(&body.appearance, &head.appearance);
        let own_map = self.detail().head_maps;
        for part in &whole.drawn.parts {
            if part.name == HEAD_PIECE {
                let skin = &mut whole.drawn.materials[part.material as usize].base;
                skin.base_color = tint;
                if !own_map {
                    skin.base_color_texture = None;
                }
                skin.emissive_texture = None;
                skin.metallic_roughness_texture = None;
                skin.normal_map_texture = None;
                skin.occlusion_texture = None;
            }
        }
        let mut drawn = whole.drawn.only(|part| match part.shown {
            Shown::Uncovered(_) => part.name == HEAD_PIECE,
            _ => true,
        });

        let mut clips = clips.to_vec();
        clips.sort_unstable();
        clips.dedup();
        for clip in clips {
            if clip == HairClipMode::Full {
                continue;
            }
            cut.clip = clip;
            let (world, spawned) = self.make(&equipped, Some(&cut));
            let mut cut = capture(&world, &spawned)?
                .drawn
                .only(|part| HAIR_PARTS.contains(&part.name.as_str()));
            mark_hair(&mut cut, clip);
            if distant {
                far.extend(part_pieces(&cut, &ibp, |_| true, false));
            }
            drawn.append(cut);
        }
        self.near_parts(&mut drawn);
        hair_as_cards(&mut far, &drawn);

        let morph_names = world
            .get::<AshlarPerson>(spawned.root)
            .map(|person| person.morph_names.clone())
            .unwrap_or_default();
        Ok(CookedHead {
            fits: whole.fit(),
            bones: u16::try_from(whole.bones.len()).unwrap_or(u16::MAX),
            morph_names,
            drawn,
            distant: far,
        })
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
            let ours = |part: &CookedPart| slots.get(part.name.as_str()) == Some(&worn.slot);
            let drawn = dressed.drawn.only(ours);
            if drawn.parts.is_empty() {
                continue;
            }
            let distant = if self.detail().distant {
                part_pieces(&dressed.drawn, &dressed.inverse_bindposes, ours, true)
            } else {
                Vec::new()
            };
            garments.push(CookedGarment {
                slot: format!("{:?}", worn.slot).to_lowercase(),
                fits,
                bones,
                covers: worn.covers,
                hair: worn.hair,
                drawn,
                distant,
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

/// How the colour of `head`'s skin is drawn over maps baked for `body`'s: the one's
/// albedo over the other's, a channel at a time, which is one for a person's own body.
fn skin_tint(body: &AppearanceSpec, head: &AppearanceSpec) -> [f32; 4] {
    let (body, head) = (body.skin_albedo_linear(), head.skin_albedo_linear());
    [head[0] / body[0], head[1] / body[1], head[2] / body[2], 1.0]
}

/// Cuts the skin among `drawn` into [`SKIN_PIECES`] and the body proper. `regions` is the
/// region of each of the skin's triangles. A piece with no triangles is left out.
///
/// The pieces share the skin's material, and each vertex keeps the normal and tangent it
/// had in the whole skin, so there is no seam where two meet. Only the head keeps the
/// face's shapes, and they do not move it where it meets the body, which has none.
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
    let proper = BodyRegionMask(ALL_REGIONS & !cut_off.0);
    let mut cuts: Vec<(String, BodyRegionMask)> = SKIN_PIECES
        .iter()
        .map(|(name, mask)| ((*name).to_owned(), *mask))
        .collect();
    cuts.insert(1, (skin.name.clone(), proper));
    // Where the head meets the body: the positions of the body's vertices.
    let key = |position: [f32; 3]| position.map(f32::to_bits);
    let body_edge: HashSet<[u32; 3]> = whole
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(regions)
        .filter(|(_, region)| !BodyRegionMask::HEAD_AND_NECK.contains(**region))
        .flat_map(|(triangle, _)| triangle.iter())
        .map(|&vertex| key(whole.positions[vertex as usize]))
        .collect();
    let mut pieces = Vec::new();
    for (name, mask) in cuts {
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
        let head = name == HEAD_PIECE;
        let mut mesh = piece_of(&whole, &triangles, head);
        let mut part = skin.clone();
        part.name = name;
        part.shown = Shown::Uncovered(mask);
        if head {
            for (vertex, position) in mesh.positions.iter().enumerate() {
                if body_edge.contains(&key(*position)) {
                    for morph in &mut mesh.morphs {
                        morph.positions[vertex] = [0.0; 3];
                        morph.normals[vertex] = [0.0; 3];
                    }
                }
            }
        } else {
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

/// The revision of what the cook writes into files whose layout has not changed. A cache
/// of cooked people keys on it beside the files' versions, so a cook that writes other
/// shapes or materials into the same layout is cooked again.
///
/// Revision 1 turns a shape's normals over the skin as one surface, where they were turned
/// over it cut along its seams. Revision 2 shades the inside of the mouth by how far into
/// it a vertex is. Revision 3 cuts the shoulders' skin into a piece of their own, and 4
/// stands trim off the cloth under it.
pub const COOK_REVISION: u32 = 4;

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
        clips: Vec::new(),
        distant: Vec::new(),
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
    use std::collections::HashMap;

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

    fn body() -> CookedBody {
        workshop()
            .cook_body(&CharacterSpec::default(), &[])
            .expect("the default body cooks")
    }

    fn head(of: &CharacterSpec, clips: &[HairClipMode]) -> CookedHead {
        workshop()
            .cook_head(&CharacterSpec::default(), of, HairStyle::default(), clips)
            .expect("the head cooks")
    }

    #[test]
    fn a_head_cooked_with_maps_of_its_own_keeps_its_colour_map_and_no_other() {
        let skin_of = |head: &CookedHead| {
            let part = head
                .drawn
                .parts
                .iter()
                .find(|part| part.name == HEAD_PIECE)
                .expect("the head's skin");
            head.drawn.materials[part.material as usize].base.clone()
        };
        let street = skin_of(&head(&stranger(), &[]));
        let own = PeopleWorkshop::new(
            build_synthetic_pack(),
            PeopleDetail {
                head_maps: true,
                ..workshop().detail()
            },
        )
        .cook_head(
            &CharacterSpec::default(),
            &stranger(),
            HairStyle::default(),
            &[],
        )
        .expect("the head cooks");
        let close = skin_of(&own);
        assert_eq!(street.base_color_texture, None, "drawn in the body's maps");
        let map = close.base_color_texture.expect("a colour map of its own");
        assert_eq!(own.drawn.images[map as usize].width, 64);
        assert_eq!(
            (
                close.normal_map_texture,
                close.metallic_roughness_texture,
                close.occlusion_texture
            ),
            (None, None, None),
            "the body's other maps serve it"
        );
        assert_eq!(
            close.base_color, street.base_color,
            "the person's colouring"
        );
    }

    /// Somebody else, whose head is not the default body's.
    fn stranger() -> CharacterSpec {
        let mut spec = CharacterSpec::random(7);
        spec.phenotype.sex = -0.9;
        spec.phenotype.weight = 0.8;
        spec.appearance.melanin = 0.7;
        spec
    }

    fn garments(wardrobe: &WardrobeSpec) -> Vec<CookedGarment> {
        workshop()
            .cook_garments(&CharacterSpec::default(), wardrobe)
            .expect("the wardrobe cooks")
    }

    fn triangles(drawn: &CookedDrawn, part: &CookedPart) -> usize {
        drawn.meshes[part.mesh as usize].indices.len() / 3
    }

    fn skin(drawn: &CookedDrawn) -> Vec<&CookedPart> {
        drawn
            .parts
            .iter()
            .filter(|part| matches!(part.shown, Shown::Uncovered(_)))
            .collect()
    }

    #[test]
    fn a_body_and_its_head_hold_the_whole_skin_in_pieces_and_the_head_the_rest() {
        let body = body();
        body.check().expect("every index points at something");
        assert!(body.bones.len() > 20, "{} bones", body.bones.len());
        assert_eq!(body.inverse_bindposes.len(), body.bones.len());
        let pieces = skin(&body.drawn);
        assert_eq!(
            pieces.len(),
            body.drawn.parts.len(),
            "a body is its skin and nothing else"
        );
        assert_eq!(pieces.len(), SKIN_PIECES.len(), "six pieces and the proper");
        assert!(pieces.iter().all(|part| part.role == PartRole::Other
            && part.morph_weights == 0
            && part.material == pieces[0].material));
        assert!(matches!(
            body.drawn.materials[pieces[0].material as usize].kind,
            MaterialKind::Skin { .. }
        ));

        let head = head(&CharacterSpec::default(), &[HairClipMode::UnderBrim]);
        head.check().expect("every index points at something");
        assert_eq!(head.fits, body.fit());
        let face = skin(&head.drawn);
        assert_eq!(face.len(), 1);
        assert_eq!(face[0].name, HEAD_PIECE);
        assert_eq!(
            face[0].role,
            PartRole::Body,
            "the head carries the face's shapes"
        );
        assert_eq!(usize::from(face[0].morph_weights), head.morph_names.len());
        let whole = generate_character(
            &build_synthetic_pack(),
            &CharacterSpec::default(),
            BodyRegionMask::NONE,
        )
        .expect("the bare body");
        assert_eq!(
            pieces
                .iter()
                .map(|part| triangles(&body.drawn, part))
                .sum::<usize>()
                + triangles(&head.drawn, face[0]),
            whole.body_mesh.indices.len() / 3,
            "every triangle of the skin is in one piece"
        );
        let cuts: Vec<HairClipMode> = head
            .drawn
            .parts
            .iter()
            .filter_map(|part| match part.shown {
                Shown::Hair(clip) => Some(clip),
                _ => None,
            })
            .collect();
        assert!(cuts.contains(&HairClipMode::Full), "{cuts:?}");
        assert!(cuts.contains(&HairClipMode::UnderBrim), "{cuts:?}");
        for part in body.drawn.parts.iter().chain(&head.drawn.parts) {
            assert_eq!(part.visible_to, near_only(&part.name), "{}", part.name);
        }
        assert!(
            head.drawn.parts.iter().any(|part| !part.casts_shadows),
            "street detail leaves the small parts out of the shadow passes"
        );
    }

    #[test]
    fn a_head_is_drawn_with_the_bodys_maps_in_its_own_colouring() {
        let body = body();
        let skin_of = |drawn: &CookedDrawn| {
            let part = skin(drawn)[0].clone();
            drawn.materials[part.material as usize].clone()
        };
        let own = skin_of(&head(&CharacterSpec::default(), &[]).drawn);
        let theirs = skin_of(&head(&stranger(), &[]).drawn);
        let body_skin = skin_of(&body.drawn);
        for material in [&own, &theirs] {
            assert_eq!(material.base.base_color_texture, None, "no maps of its own");
            assert_eq!(material.base.normal_map_texture, None);
            assert_eq!(material.base.metallic_roughness_texture, None);
        }
        // The body's own head is in the body's colouring, so its owner keeps their material.
        assert_eq!(own.base.base_color, body_skin.base.base_color);
        assert_eq!(own.kind, body_skin.kind);
        // A darker person's skin is drawn darker over the same maps.
        assert!(
            theirs.base.base_color[0] < 0.9,
            "{:?}",
            theirs.base.base_color
        );
        let MaterialKind::Skin { params } = theirs.kind else {
            panic!("a skin material");
        };
        assert!((params[0] - 0.7).abs() < 1e-6, "the head's melanin");
    }

    #[test]
    fn another_persons_head_fits_the_body_and_meets_its_neck_without_a_seam() {
        let body = body();
        let mine = head(&CharacterSpec::default(), &[]);
        let theirs = head(&stranger(), &[]);
        assert_eq!(theirs.fits, body.fit());
        let piece =
            |head: &CookedHead| head.drawn.meshes[skin(&head.drawn)[0].mesh as usize].clone();
        let (mine, theirs) = (piece(&mine), piece(&theirs));
        assert_eq!(mine.positions.len(), theirs.positions.len());
        assert_ne!(mine.positions, theirs.positions, "a face of their own");
        // Where the head meets the body, its vertices are the body's in every respect.
        let key = |position: [f32; 3], uv: [f32; 2]| {
            [position[0], position[1], position[2], uv[0], uv[1]].map(f32::to_bits)
        };
        let mut edge = HashMap::new();
        for part in skin(&body.drawn) {
            let mesh = &body.drawn.meshes[part.mesh as usize];
            for (vertex, position) in mesh.positions.iter().enumerate() {
                edge.insert(
                    key(*position, mesh.uvs[vertex]),
                    (mesh.normals[vertex], mesh.tangents[vertex]),
                );
            }
        }
        let mut met = 0;
        for (vertex, position) in theirs.positions.iter().enumerate() {
            if let Some((normal, tangent)) = edge.get(&key(*position, theirs.uvs[vertex])) {
                met += 1;
                assert_eq!(theirs.normals[vertex], *normal);
                assert_eq!(theirs.tangents[vertex], *tangent);
                for morph in &theirs.morphs {
                    assert_eq!(morph.positions[vertex], [0.0; 3], "{}", morph.name);
                }
            }
        }
        assert!(met >= 8, "the head meets the body at {met} vertices");
    }

    #[test]
    fn a_wardrobe_cooks_to_a_garment_a_slot_that_fits_the_body_and_covers_what_it_did() {
        let wardrobe = OutfitPreset::Gambeson.build();
        let garments = garments(&wardrobe);
        let fit = body().fit();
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
        let body = body();
        let bytes = body.to_bytes().expect("it encodes");
        assert_eq!(CookedBody::from_bytes(&bytes).expect("it decodes"), body);
        let head = head(&stranger(), &[]);
        let bytes = head.to_bytes().expect("it encodes");
        assert_eq!(CookedHead::from_bytes(&bytes).expect("it decodes"), head);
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
