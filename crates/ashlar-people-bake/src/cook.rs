//! Cooking people: making them once and writing down what was made, as files a game
//! loads.
//!
//! What each part is drawn with is [`crate::recipe`]'s; this module cuts it into files.
//! A body is cooked bare, so nothing is cut from its skin, and the skin is then cut into
//! pieces by region for a game to hide what a garment covers. The head and the neck are
//! one of those pieces, and go to the head with the face's parts and the hair; a head is
//! cooked for each person on a body, with that person's head put on it. Garments are
//! cooked on the same body, dressed in the whole wardrobe so each is cut in the company
//! it will be worn in, and split a slot at a time.

use std::collections::{HashMap, HashSet};

use ashlar_people::{
    AppearanceSpec, BodyRegion, BodyRegionMask, CharacterSpec, HairClipMode, PackAbility, PackPart,
    cooked::{
        CookedAttach, CookedBody, CookedBone, CookedClip, CookedDrawn, CookedGarment, CookedHead,
        CookedMaterial, CookedMesh, CookedMorph, CookedPart, CookedShapeTrack, CookedSocket,
        PartRole, Shown, part_names,
    },
    generate_character_with_head,
};
use ashlar_people_anim::{
    self as anim, Clip, GenericMotionClip, Motion, Retarget, Rig, onto_skeleton, retarget,
    retarget_generic,
};
use ashlar_people_skin::{
    HairStyle, PortraitMeshes, build_hair_cards_mesh, build_procedural_hair_mesh,
};
use ashlar_people_wardrobe::{EquipmentSlot, EquippedCharacter, WardrobeError, WardrobeSpec};
use glam::{Quat, Vec3};
use thiserror::Error;

use crate::{
    PeopleWorkshop,
    distant::{hair_as_cards, part_pieces, skin_pieces, whole_pieces},
    recipe::{Baked, Order, Own, push_image, push_mesh},
};

/// Every region of the skin.
const ALL_REGIONS: u32 = (1 << 24) - 1;

/// A clip read from a `.bvh` or glTF file, to cook onto a body with
/// [`PeopleWorkshop::cook_body_with_clips`].
#[derive(Clone, Debug)]
pub struct ImportedClip {
    /// The clip, as [`anim::from_bvh`] or [`anim::from_gltf`] read it.
    pub clip: GenericMotionClip,
    /// Whether it loops: its travel along the ground is then taken out and given as its
    /// speed.
    pub looped: bool,
}

/// The revision of what the cook writes into files whose layout has not changed. A cache
/// of cooked people keys on it beside the files' versions, so a cook that writes other
/// shapes or materials into the same layout is cooked again.
///
/// Revision 1 turns a shape's normals over the skin as one surface, where they were turned
/// over it cut along its seams. Revision 2 shades the inside of the mouth by how far into
/// it a vertex is. Revision 3 cuts the shoulders' skin into a piece of their own, and 4
/// stands trim off the cloth under it. Revisions 5 and 6 are the cook without Bevy: the
/// maps filtered by `ashlar-material`'s mip chain, the garments baked from its graphs, and
/// the skin kept in its triangle order until it is cut. Revision 7 keeps each face and
/// hair map's baked bytes as its first level, bakes the cards from their planes, keeps the
/// layered parts in their authored triangle order, colours a bald head's far pieces from
/// the bake its near head is drawn with, and puts back the far skin's normals and the
/// garments' stand-off of half a level's error. Revision 9 measures the waist
/// above the hip crease and can bake leg-driven corrections into short hems.
/// Revision 10 adds long skirt controls and updated fabric, footwear,
/// hair and face cooks. Rebuild cached looks with the same recipes.
pub const COOK_REVISION: u32 = 10;

/// Parts whose shadows are dropped when `PeopleDetail::small_shadows` is false.
const SHADOWLESS: [&str; 13] = part_names::THIN_SHADOW;

/// Whether a part of that name casts shadows at a detail that leaves small parts out of
/// the shadow passes.
#[must_use]
pub fn casts_thin_shadow(name: &str) -> bool {
    !SHADOWLESS.iter().any(|word| name.contains(word))
}

/// Where a slot's garment lies among the others, innermost first.
#[must_use]
pub const fn slot_layer_order(slot: EquipmentSlot) -> u8 {
    match slot {
        EquipmentSlot::Legs => 0,
        EquipmentSlot::Torso => 1,
        EquipmentSlot::Outer => 2,
        EquipmentSlot::Footwear => 3,
        EquipmentSlot::Armor => 4,
        EquipmentSlot::Hands => 5,
        EquipmentSlot::Belt => 6,
        EquipmentSlot::Cloak => 7,
        EquipmentSlot::Headwear => 8,
    }
}

/// Why a person was not cooked.
#[derive(Debug, Error)]
pub enum CookError {
    /// The body or the clothes could not be made from the recipe.
    #[error("the person was not made: {0}")]
    Make(#[from] WardrobeError),
    /// Something generated cannot be represented in a cooked file.
    #[error("`{part}` cannot be cooked: {why}")]
    Part {
        /// The name of the part or asset.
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
const HAIR_PARTS: [&str; 2] = [part_names::HAIR, part_names::HAIR_CARDS];

/// The name of the piece of skin that is the head and the neck, which carries the face's
/// shapes and goes to the head.
const HEAD_PIECE: &str = part_names::HEAD;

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

/// How far off a part of that name is still worth a draw, in metres, or `None` for a
/// part that is drawn at any distance.
///
/// Lashes, brows, the tear line and the mouth's inside are a few pixels at ten metres.
/// Buttons, buckles and laces last a little longer. Hair cards are a third of a
/// person's triangles, and past thirty metres the hair's volume under them reads the same.
#[must_use]
pub fn near_only(name: &str) -> Option<f32> {
    let any = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if any(&part_names::FACE_DETAIL) {
        Some(12.0)
    } else if any(&part_names::TRIM) {
        Some(22.0)
    } else if any(&[part_names::CARDS]) {
        Some(30.0)
    } else {
        None
    }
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
        travel: clip.travel().to_vec(),
        contacts: clip.contacts().map(<[_]>::to_vec).unwrap_or_default(),
        shapes: clip
            .shapes()
            .iter()
            .map(|track| CookedShapeTrack {
                name: track.name.clone(),
                weights: track.weights.clone(),
            })
            .collect(),
    }
}

/// The envelope hash of the body `equipped` was made on: its whole deformed surface,
/// before anything a wardrobe hides is cut from it, so a body bare and the same body
/// dressed hash the same.
fn envelope_of(equipped: &EquippedCharacter) -> u64 {
    CookedBody::compute_envelope_hash(
        &equipped
            .character
            .deformed_canonical_positions
            .iter()
            .map(Vec3::to_array)
            .collect::<Vec<_>>(),
    )
}

/// What a cooked head or garment carries to say which body it fits.
fn fit_of(
    bones: &[CookedBone],
    inverse_bindposes: &[[f32; 16]],
    sockets: Vec<CookedSocket>,
    envelope_hash: u64,
) -> u64 {
    CookedBody {
        bones: bones.to_vec(),
        inverse_bindposes: inverse_bindposes.to_vec(),
        sockets,
        envelope_hash,
        drawn: CookedDrawn::default(),
        clips: Vec::new(),
        distant: Vec::new(),
    }
    .fit()
}

impl PeopleWorkshop {
    /// Makes the body a recipe describes, bare, and returns it cooked: its skin below the
    /// neck cut into pieces by region, and each take retargeted onto its skeleton as a
    /// clip. Its head is cooked by [`Self::cook_head`].
    ///
    /// # Errors
    ///
    /// A [`CookError`] when the recipe does not evaluate or the skin does not cut.
    pub fn cook_body(
        &self,
        spec: &CharacterSpec,
        takes: &[(Retarget, &Motion)],
    ) -> Result<CookedBody, CookError> {
        self.cook_body_with_clips(spec, takes, &[])
    }

    /// [`Self::cook_body`], with `clips` from `.bvh` or glTF files played on the body as
    /// well as the motion model's `takes`.
    ///
    /// A clip that names every one of its bones on the body's skeleton was made for it, a
    /// glTF character's own animation, and plays bone for bone ([`onto_skeleton`]). Any
    /// other is retargeted onto the body's [`Rig`] ([`retarget_generic`]).
    ///
    /// A body whose pack brings its own materials (no [`PackAbility::GeneratedFace`]) is
    /// drawn in them: its skin a part a material, with its other meshes. Where the pack
    /// says where its head leaves it ([`PackAbility::HeadSeam`]) the body is cooked
    /// without its head, which [`Self::cook_head_wearing`] cooks, and otherwise whole.
    ///
    /// # Errors
    ///
    /// A [`CookError`] when the recipe does not evaluate, the skin does not cut, or a clip
    /// neither fits the skeleton nor has a rig to be retargeted onto.
    ///
    /// [`PackAbility::HeadSeam`]: ashlar_people::PackAbility::HeadSeam
    /// [`PackAbility::GeneratedFace`]: ashlar_people::PackAbility::GeneratedFace
    pub fn cook_body_with_clips(
        &self,
        spec: &CharacterSpec,
        takes: &[(Retarget, &Motion)],
        clips_in: &[ImportedClip],
    ) -> Result<CookedBody, CookError> {
        self.cook_body_wearing(spec, &[], takes, clips_in)
    }

    /// [`Self::cook_body_with_clips`], for a body that will wear the pack's own parts
    /// `wears` ([`BodyPack::parts`]).
    ///
    /// The body is the same whatever it wears, but for one thing the cook does to its
    /// skin: where hair made as cards lies close over it, it is put in the hair's shade.
    /// Which hair is the hair of the parts named here. [`Self::cook_parts`] cooks the
    /// parts themselves.
    ///
    /// # Errors
    ///
    /// What [`Self::cook_body_with_clips`] gives, and a [`CookError`] for a name that is
    /// no part of the pack.
    ///
    /// [`BodyPack::parts`]: ashlar_people::BodyPack::parts
    pub fn cook_body_wearing(
        &self,
        spec: &CharacterSpec,
        wears: &[&str],
        takes: &[(Retarget, &Motion)],
        clips_in: &[ImportedClip],
    ) -> Result<CookedBody, CookError> {
        for name in wears {
            self.part(name)?;
        }
        self.check_dyes(spec)?;
        let equipped = self.dress(spec, &bare())?;
        let (bones, inverse_bindposes, sockets, rig) = build_cooked_skeleton(&equipped);
        let envelope_hash = envelope_of(&equipped);

        let mut drawn = CookedDrawn::default();
        let distant = if self.pack.has(PackAbility::GeneratedFace) {
            self.push_body_skin(&mut drawn, &equipped, true, false);
            let distant = if self.detail.distant {
                skin_pieces(
                    &drawn,
                    &inverse_bindposes,
                    &equipped.character.body_regions,
                    BodyRegionMask(ALL_REGIONS & !BodyRegionMask::HEAD_AND_NECK.0),
                )
            } else {
                Vec::new()
            };
            cut_skin(&mut drawn, &equipped.character.body_regions)?;
            drawn = drawn
                .only(|part| matches!(part.shown, Shown::Uncovered(_)) && part.name != HEAD_PIECE);
            self.apply_near_parts(&mut drawn);
            distant
        } else {
            // Its parts are drawn at every distance of the street level: which are small
            // enough to leave out the library tells by its own names, and a pack's hair
            // called `cards` has no shell under it to stand in.
            self.push_own(&mut drawn, &equipped, Own::Body { wears });
            if self.detail.distant {
                whole_pieces(&drawn, &inverse_bindposes)
            } else {
                Vec::new()
            }
        };

        let mut clips = Vec::new();
        if let Some(rig) = &rig {
            for (how, motion) in takes {
                if let Some(clip) = retarget(motion, rig, how) {
                    clips.push(cooked_clip(&clip));
                }
            }
        }
        for imported in clips_in {
            let source = &imported.clip;
            let own = source
                .bone_names
                .iter()
                .all(|name| bones.iter().any(|bone| bone.name == *name));
            let clip = if own {
                onto_skeleton(source, &bones, imported.looped)
                    .map_err(|e| refuse(&source.name, e.to_string()))?
            } else {
                let rig = rig.as_ref().ok_or_else(|| {
                    refuse(
                        &source.name,
                        "it names bones the skeleton lacks, and the skeleton has no pelvis, \
                         arms and legs to retarget it onto",
                    )
                })?;
                retarget_generic(source, rig, imported.looped)
                    .ok_or_else(|| refuse(&source.name, "no bone of it maps onto the rig"))?
            };
            clips.push(cooked_clip(&clip));
        }

        Ok(CookedBody {
            bones,
            inverse_bindposes,
            sockets,
            envelope_hash,
            drawn,
            clips,
            distant,
        })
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
    /// A [`CookError`] when the recipe does not evaluate or the skin does not cut.
    #[allow(
        clippy::too_many_lines,
        reason = "the head, its far pieces and each cut of the hair, in the order they depend"
    )]
    pub fn cook_head(
        &self,
        body: &CharacterSpec,
        head: &CharacterSpec,
        hair: HairStyle,
        clips: &[HairClipMode],
    ) -> Result<CookedHead, CookError> {
        self.pack.needs(PackAbility::HeadSeam).map_err(|lacking| {
            refuse(
                &self.pack.name,
                format!("a head is not cooked of it: {lacking}"),
            )
        })?;
        if !self.pack.has(PackAbility::GeneratedFace) {
            if hair != HairStyle::Bald {
                return Err(refuse(
                    &self.pack.name,
                    format!(
                        "no hair is grown on it: {}",
                        PackAbility::GeneratedFace.lacking()
                    ),
                ));
            }
            return self.cook_head_wearing(body, head, &[]);
        }
        let mut equipped = self.dress(body, &bare())?;
        let envelope_hash = envelope_of(&equipped);
        if head != body {
            equipped.character =
                generate_character_with_head(&self.pack, body, head, BodyRegionMask::NONE)
                    .map_err(WardrobeError::from)?;
            self.keep_expressions(&mut equipped.character);
        }
        let (bones, inverse_bindposes, sockets, _) = build_cooked_skeleton(&equipped);
        let fits = fit_of(&bones, &inverse_bindposes, sockets, envelope_hash);

        // The near head is drawn with the body's maps unless it keeps its own, and the
        // body is baked with hair, so the head's bake is bald only where its own map is
        // drawn: its far pieces are coloured from the bake its near head shows.
        let bake_skin_maps = self.detail.head_maps || self.detail.distant;
        let bald = hair == HairStyle::Bald && self.detail.head_maps;
        let mut whole = CookedDrawn::default();
        self.push_body_skin(&mut whole, &equipped, bake_skin_maps, bald);
        self.push_mouth_aux(&mut whole, &equipped);
        let portrait = PortraitMeshes::build(
            &equipped.character,
            &self.pack.mesh,
            hair,
            HairClipMode::Full,
        );
        let (hair_mat_idx, hair_cards_mat_idx) =
            self.push_portrait_parts(&mut whole, &equipped, &portrait);

        // The head's maps are its person's own, so its skin is coloured as theirs already
        // and is not drawn in their colouring again.
        let mut far = if self.detail.distant {
            let mut pieces = skin_pieces(
                &whole,
                &inverse_bindposes,
                &equipped.character.body_regions,
                BodyRegionMask::HEAD_AND_NECK,
            );
            for piece in &mut pieces {
                piece.skin = false;
            }
            pieces
        } else {
            Vec::new()
        };

        cut_skin(&mut whole, &equipped.character.body_regions)?;
        mark_hair(&mut whole, HairClipMode::Full);
        if self.detail.distant {
            far.extend(part_pieces(&whole, &inverse_bindposes, |_| true, false));
        }

        let tint = skin_tint(&body.appearance, &head.appearance);
        let own_map = self.detail.head_maps;
        for part in &whole.parts {
            if part.name == HEAD_PIECE {
                let skin = &mut whole.materials[part.material as usize].base;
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

        let mut drawn = whole.only(|part| match part.shown {
            Shown::Uncovered(_) => part.name == HEAD_PIECE,
            _ => true,
        });

        // The other cuts of the hair are drawn in the uncut hair's materials, so only
        // their meshes are made.
        let mut unique_clips = clips.to_vec();
        unique_clips.sort_unstable();
        unique_clips.dedup();
        let character = &equipped.character;
        let (spec, pos, skel) = (
            &character.spec,
            &character.deformed_canonical_positions,
            &character.skeleton,
        );
        let look = &spec.appearance;
        for clip in unique_clips {
            if clip == HairClipMode::Full {
                continue;
            }
            let mut cut = CookedDrawn::default();
            let shell =
                build_procedural_hair_mesh(hair, clip, &self.pack.mesh, pos, skel, look, spec.seed)
                    .zip(hair_mat_idx)
                    .map(|(mesh, material)| (mesh, material, part_names::HAIR, Order::Cache));
            let cards =
                build_hair_cards_mesh(hair, clip, &self.pack.mesh, pos, skel, look, spec.seed)
                    .zip(hair_cards_mat_idx)
                    .map(|(mesh, material)| {
                        (mesh, material, part_names::HAIR_CARDS, Order::Authored)
                    });
            for (mesh, material, name, order) in shell.into_iter().chain(cards) {
                let mut one =
                    extract_single_material(&whole, whole.materials[material as usize].clone());
                let mesh_i = push_mesh(&mut one, &mesh, None, order);
                one.parts.push(CookedPart {
                    name: name.into(),
                    mesh: mesh_i,
                    material: 0,
                    attach: CookedAttach::Skin,
                    casts_shadows: self.part_casts_shadows(name, true),
                    visible_to: None,
                    morph_weights: 0,
                    role: PartRole::Other,
                    shown: Shown::Hair(clip),
                });
                cut.append(one);
            }
            if self.detail.distant && !cut.parts.is_empty() {
                far.extend(part_pieces(&cut, &inverse_bindposes, |_| true, false));
            }
            drawn.append(cut);
        }

        self.apply_near_parts(&mut drawn);
        hair_as_cards(&mut far, &drawn);

        let morph_names = character
            .body_mesh
            .morph_targets
            .iter()
            .map(|m| m.name.clone())
            .collect();

        Ok(CookedHead {
            fits,
            bones: u16::try_from(bones.len()).unwrap_or(u16::MAX),
            morph_names,
            drawn,
            distant: far,
        })
    }

    /// Makes the head of the person `head` describes on the body `body` describes, of a
    /// pack drawn in its own materials, and returns it cooked: the skin of its head and
    /// neck, and the meshes no part is made of that only the head's bones move, its
    /// eyes, teeth and lashes. It fits the body [`Self::cook_body_wearing`] makes of
    /// `body`, which is cooked without them.
    ///
    /// With another person as `head` the head has their shape, giving way down the neck
    /// to the body's own, and their dyes. The skin meets along the neck only where both
    /// are dyed alike there.
    ///
    /// `wears` names the parts the head is cooked to wear, as for the body: its skin is
    /// in the shade of their hair.
    ///
    /// # Errors
    ///
    /// A [`CookError`] when the pack lacks [`PackAbility::HeadSeam`] or
    /// [`PackAbility::HumanoidRegions`], when its face is generated, which
    /// [`Self::cook_head`] cooks, when the recipe does not evaluate, or for a name that
    /// is no part of the pack.
    pub fn cook_head_wearing(
        &self,
        body: &CharacterSpec,
        head: &CharacterSpec,
        wears: &[&str],
    ) -> Result<CookedHead, CookError> {
        for ability in [PackAbility::HeadSeam, PackAbility::HumanoidRegions] {
            self.pack.needs(ability).map_err(|lacking| {
                refuse(
                    &self.pack.name,
                    format!("a head is not cooked of it: {lacking}"),
                )
            })?;
        }
        if self.pack.has(PackAbility::GeneratedFace) {
            return Err(refuse(
                &self.pack.name,
                "its head is generated, with hair grown on it and no parts to wear; \
                 `cook_head` cooks it",
            ));
        }
        for name in wears {
            self.part(name)?;
        }
        self.check_dyes(head)?;
        let mut equipped = self.dress(body, &bare())?;
        let envelope_hash = envelope_of(&equipped);
        if head != body {
            equipped.character =
                generate_character_with_head(&self.pack, body, head, BodyRegionMask::NONE)
                    .map_err(WardrobeError::from)?;
        }
        let (bones, inverse_bindposes, sockets, _) = build_cooked_skeleton(&equipped);
        let fits = fit_of(&bones, &inverse_bindposes, sockets, envelope_hash);

        let mut drawn = CookedDrawn::default();
        self.push_own(&mut drawn, &equipped, Own::Head { wears });
        if drawn.parts.is_empty() {
            return Err(refuse(
                &self.pack.name,
                "no skin of it is in the regions of the head and the neck",
            ));
        }
        let distant = if self.detail.distant {
            whole_pieces(&drawn, &inverse_bindposes)
        } else {
            Vec::new()
        };
        // The shapes of the face are those of the piece an expression is set on.
        let morph_names = drawn
            .parts
            .iter()
            .find(|part| part.role == PartRole::Body)
            .map(|part| {
                drawn.meshes[part.mesh as usize]
                    .morphs
                    .iter()
                    .map(|morph| morph.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        Ok(CookedHead {
            fits,
            bones: u16::try_from(bones.len()).unwrap_or(u16::MAX),
            morph_names,
            drawn,
            distant,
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
        self.pack.needs(PackAbility::Measures).map_err(|lacking| {
            refuse(
                &self.pack.name,
                format!("no garment is cut for it: {lacking}"),
            )
        })?;
        let equipped = self.dress(spec, wardrobe)?;
        if self.detail.cloth
            && let Some(sim) = equipped.simulated_cloth.first()
        {
            return Err(refuse(
                &sim.mesh_name,
                "it is simulated cloth; cook with a detail whose `cloth` is off",
            ));
        }
        let (bones, inverse_bindposes, sockets, _) = build_cooked_skeleton(&equipped);
        let fits = fit_of(&bones, &inverse_bindposes, sockets, envelope_of(&equipped));

        let slots = slots_of(&equipped)?;
        let mut dressed = CookedDrawn::default();
        self.push_equipment(&mut dressed, &mut Baked::new(), &equipped)?;
        self.apply_near_parts(&mut dressed);

        let bone_count = u16::try_from(bones.len()).unwrap_or(u16::MAX);
        let mut garments = Vec::new();
        for worn in &equipped.worn {
            let ours = |part: &CookedPart| slots.get(part.name.as_str()) == Some(&worn.slot);
            let drawn = dressed.only(ours);
            if drawn.parts.is_empty() {
                continue;
            }
            let distant = if self.detail.distant {
                part_pieces(&dressed, &inverse_bindposes, ours, true)
            } else {
                Vec::new()
            };
            garments.push(CookedGarment {
                slot: format!("{:?}", worn.slot).to_lowercase(),
                layer_order: slot_layer_order(worn.slot),
                fits,
                bones: bone_count,
                covers: worn.covers,
                hair: worn.hair,
                drawn,
                distant,
            });
        }
        Ok(garments)
    }

    /// Refuses a colour `spec` gives the character that the pack cannot take: see
    /// [`BodyPack::check_dyes`](ashlar_people::BodyPack::check_dyes).
    fn check_dyes(&self, spec: &CharacterSpec) -> Result<(), CookError> {
        self.pack
            .check_dyes(&self.pack.dyes_of(spec))
            .map_err(|wrong| refuse(&self.pack.name, wrong.to_string()))
    }

    /// The part of the pack called `name`.
    fn part(&self, name: &str) -> Result<&PackPart, CookError> {
        self.pack.part(name).ok_or_else(|| {
            let has: Vec<&str> = self
                .pack
                .parts
                .iter()
                .map(|part| part.name.as_str())
                .collect();
            refuse(
                name,
                if has.is_empty() {
                    format!("the pack `{}` has no parts", self.pack.name)
                } else {
                    format!(
                        "it is no part of the pack `{}`, whose parts are {}",
                        self.pack.name,
                        has.join(", ")
                    )
                },
            )
        })
    }

    /// Cooks the pack's own parts `names` ([`BodyPack::parts`]) for the body `spec`
    /// describes, a garment each, in the order named: a head of hair, a dress, a pair of
    /// boots that came with the character and that it puts on and takes off.
    ///
    /// Each fits the body [`Self::cook_body`] makes of the same `spec`, whatever that
    /// body was cooked to wear. A part is drawn in the pack's own materials and carries
    /// the shapes of the face that move it and the sways that swing it.
    ///
    /// # Errors
    ///
    /// A [`CookError`] when the recipe does not evaluate, or for a name that is no part
    /// of the pack.
    ///
    /// [`BodyPack::parts`]: ashlar_people::BodyPack::parts
    pub fn cook_parts(
        &self,
        spec: &CharacterSpec,
        names: &[&str],
    ) -> Result<Vec<CookedGarment>, CookError> {
        self.cook_parts_under(spec, spec, names)
    }

    /// [`Self::cook_parts`], for the body `body` describes with the head of the person
    /// `head` describes on it: hair, a hat or a collar is then the shape that head
    /// gives it, and in that person's dyes. Each fits the body
    /// [`Self::cook_body_wearing`] makes of `body`.
    ///
    /// # Errors
    ///
    /// What [`Self::cook_parts`] gives, and a [`CookError`] where `head` is another
    /// person and the pack lacks [`PackAbility::HeadSeam`].
    pub fn cook_parts_under(
        &self,
        body: &CharacterSpec,
        head: &CharacterSpec,
        names: &[&str],
    ) -> Result<Vec<CookedGarment>, CookError> {
        let parts = names
            .iter()
            .map(|name| self.part(name))
            .collect::<Result<Vec<_>, _>>()?;
        if parts.is_empty() {
            return Ok(Vec::new());
        }
        self.check_dyes(head)?;
        let mut equipped = self.dress(body, &bare())?;
        let envelope_hash = envelope_of(&equipped);
        if head != body {
            self.pack.needs(PackAbility::HeadSeam).map_err(|lacking| {
                refuse(
                    &self.pack.name,
                    format!("its parts are not cut for another's head: {lacking}"),
                )
            })?;
            equipped.character =
                generate_character_with_head(&self.pack, body, head, BodyRegionMask::NONE)
                    .map_err(WardrobeError::from)?;
        }
        let (bones, inverse_bindposes, sockets, _) = build_cooked_skeleton(&equipped);
        let fits = fit_of(&bones, &inverse_bindposes, sockets, envelope_hash);
        let bone_count = u16::try_from(bones.len()).unwrap_or(u16::MAX);
        let mut garments = Vec::with_capacity(parts.len());
        for part in parts {
            let mut drawn = CookedDrawn::default();
            self.push_own(&mut drawn, &equipped, Own::Part(part));
            if drawn.parts.is_empty() {
                return Err(refuse(&part.name, "none of its meshes has a triangle"));
            }
            // Far off it is drawn where it was made, as it is in a body cooked whole: it
            // was made to lie on this body, and is not stood off it as a tailored
            // garment is.
            let distant = if self.detail.distant {
                whole_pieces(&drawn, &inverse_bindposes)
            } else {
                Vec::new()
            };
            garments.push(CookedGarment {
                slot: part.slot.clone(),
                layer_order: part.layer,
                fits,
                bones: bone_count,
                covers: part.covers,
                hair: part.hair,
                drawn,
                distant,
            });
        }
        Ok(garments)
    }

    /// The parts the detail draws only near, marked so.
    fn apply_near_parts(&self, drawn: &mut CookedDrawn) {
        if self.detail.near_parts {
            for part in &mut drawn.parts {
                part.visible_to = near_only(&part.name);
            }
        }
    }

    /// Whether a part of that name casts shadows at this detail.
    pub(crate) fn part_casts_shadows(&self, name: &str, default_casts: bool) -> bool {
        default_casts && (self.detail.small_shadows || casts_thin_shadow(name))
    }
}

/// A drawn set holding `mat` and only the maps it reads, renumbered from zero.
fn extract_single_material(source: &CookedDrawn, mut mat: CookedMaterial) -> CookedDrawn {
    let mut out = CookedDrawn::default();
    let mut remap = |slot: &mut Option<u32>| {
        if let Some(old) = *slot {
            *slot = Some(push_image(&mut out, source.images[old as usize].clone()));
        }
    };
    remap(&mut mat.base.base_color_texture);
    remap(&mut mat.base.emissive_texture);
    remap(&mut mat.base.metallic_roughness_texture);
    remap(&mut mat.base.normal_map_texture);
    remap(&mut mat.base.occlusion_texture);
    out.materials.push(mat);
    out
}

fn build_cooked_skeleton(
    equipped: &EquippedCharacter,
) -> (
    Vec<CookedBone>,
    Vec<[f32; 16]>,
    Vec<CookedSocket>,
    Option<Rig>,
) {
    let skel = &equipped.character.skeleton;
    let rig = Rig::new(skel);
    let relaxed = rig
        .as_ref()
        .map(|rig| anim::stand::relaxed(rig, &anim::Gait::default()));
    let bones = skel
        .bones
        .iter()
        .enumerate()
        .map(|(index, bone)| CookedBone {
            name: bone.name.clone(),
            parent: bone.parent,
            translation: bone.local_translation.to_array(),
            rotation: bone.local_rotation.to_array(),
            relaxed: relaxed
                .as_ref()
                .and_then(|pose| pose.rotations.get(index).copied())
                .unwrap_or(Quat::IDENTITY)
                .to_array(),
            relaxed_offset: match (&rig, &relaxed) {
                (Some(rig), Some(pose)) if rig.pelvis == index => pose.pelvis_offset.to_array(),
                _ => [0.0; 3],
            },
            role: bone.role.clone(),
            twist: bone.twist,
        })
        .collect();
    let inverse_bindposes = skel
        .inverse_bind_matrices()
        .iter()
        .map(glam::Mat4::to_cols_array)
        .collect();
    // Every socket the pack declares, the standard ones and its own.
    let sockets = equipped
        .character
        .sockets
        .all()
        .map(|solved| CookedSocket {
            name: solved.name.clone(),
            id: solved.id,
            bone: solved.parent_bone,
            translation: solved.local_translation.to_array(),
            rotation: solved.local_rotation.to_array(),
        })
        .collect();
    (bones, inverse_bindposes, sockets, rig)
}

/// A wardrobe with nothing in any slot.
fn bare() -> WardrobeSpec {
    WardrobeSpec::nothing()
}

fn slots_of(equipped: &EquippedCharacter) -> Result<HashMap<&str, EquipmentSlot>, CookError> {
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

fn mark_hair(drawn: &mut CookedDrawn, clip: HairClipMode) {
    for part in &mut drawn.parts {
        if HAIR_PARTS.contains(&part.name.as_str()) {
            part.shown = Shown::Hair(clip);
        }
    }
}

fn skin_tint(body: &AppearanceSpec, head: &AppearanceSpec) -> [f32; 4] {
    let (body, head) = (body.skin_albedo_linear(), head.skin_albedo_linear());
    [head[0] / body[0], head[1] / body[1], head[2] / body[2], 1.0]
}

fn cut_skin(drawn: &mut CookedDrawn, regions: &[BodyRegion]) -> Result<(), CookError> {
    let Some(at) = drawn
        .parts
        .iter()
        .position(|part| part.role == PartRole::Body)
    else {
        return Err(refuse(part_names::BODY, "the body has no skin"));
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
    let indices = if !indices.is_empty() && !old.is_empty() {
        meshopt::optimize_vertex_cache(&indices, old.len())
    } else {
        indices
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

#[cfg(test)]
mod tests {
    use ashlar_people::{
        BakedMesh, MaterialBinding, PbrFallback, build_synthetic_pack,
        cooked::{CookedBody, CookedDistant, CookedGarment, CookedImage, MaterialKind},
        generate_character,
    };
    use ashlar_people_wardrobe::{CloakStyle, OutfitPreset};

    use super::*;
    use crate::{PeopleDetail, mouth_shade};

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
    fn the_inside_of_the_mouth_darkens_and_warms_away_from_the_front_of_the_teeth() {
        let part = BakedMesh {
            name: "teeth".into(),
            positions: vec![
                Vec3::new(0.0, 1.6, 0.15),
                Vec3::new(0.03, 1.6, 0.12),
                Vec3::new(0.0, 1.6, 0.15),
            ],
            normals: vec![Vec3::Z, Vec3::X, -Vec3::Z],
            tangents: Vec::new(),
            uvs: Vec::new(),
            joint_indices: Vec::new(),
            joint_weights: Vec::new(),
            indices: vec![0, 1, 2],
            morph_targets: Vec::new(),
            material: MaterialBinding::new("teeth", PbrFallback::default()),
            colors: Vec::new(),
        };
        let shade = mouth_shade(&part, 0.15);
        let light = |c: [f32; 4]| c[0] + c[1] + c[2];
        assert!(light(shade[0]) > 4.0 * light(shade[1]), "{shade:?}");
        assert!(light(shade[0]) > light(shade[2]));
        let warmth = |c: [f32; 4]| c[0] / c[2];
        assert!(warmth(shade[1]) > warmth(shade[0]) && warmth(shade[0]) > 1.0);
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
        assert_eq!(close.base_color, street.base_color);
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
            assert_eq!(material.base.base_color_texture, None);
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
        assert_ne!(mine.positions, theirs.positions);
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
    fn long_skirts_respond_to_stride_on_all_three_dress_cuts() {
        use ashlar_people_anim::Drape;
        for preset in [
            OutfitPreset::Sundress,
            OutfitPreset::SlipDress,
            OutfitPreset::KeyholeDress,
        ] {
            let mut wardrobe = preset.build();
            wardrobe.dress.as_mut().expect("pattern").skirt_length_m = 0.83;
            let garments = workshop()
                .with_moving_hems(true)
                .cook_garments(&CharacterSpec::default(), &wardrobe)
                .expect("cut dress");
            let torso = garments.iter().find(|g| g.slot == "torso").expect("torso");
            torso.check().expect("valid drape targets");
            let panel = torso
                .drawn
                .parts
                .iter()
                .find(|p| p.name.ends_with("_skirt"))
                .expect("skirt");
            let mesh = &torso.drawn.meshes[panel.mesh as usize];
            assert_eq!(usize::from(panel.morph_weights), mesh.morphs.len());
            for channel in [0, 1, 2, 3, 4, 5, 6, 7] {
                let target = Drape::name(3 * 8 + channel);
                assert!(
                    mesh.morphs.iter().any(|m| m.name == target),
                    "{preset:?} missing {target}"
                );
            }
            for m in &mesh.morphs {
                assert!(
                    m.positions
                        .iter()
                        .chain(&m.normals)
                        .flatten()
                        .all(|v| v.is_finite())
                );
            }
        }
    }

    #[test]
    fn sewn_coat_panels_span_both_legs_only_when_closed() {
        use ashlar_people_wardrobe::{ClosureCut, JacketPattern};
        for (closure, vent, closed) in [
            (ClosureCut::Laced, 0., true),
            (ClosureCut::Buttons, 0., false),
            (ClosureCut::Laced, 0.28, false),
        ] {
            let mut wardrobe = OutfitPreset::Traveler.build();
            wardrobe.jacket = Some(JacketPattern {
                closure,
                vent_fraction: vent,
                skirt_length_m: 0.825,
                ..JacketPattern::doublet()
            });
            let parts = workshop()
                .with_moving_hems(true)
                .cook_garments(&CharacterSpec::default(), &wardrobe)
                .expect("fitted coat");
            let torso = parts
                .iter()
                .find(|part| part.slot == "torso")
                .expect("coat");
            let skirt = torso
                .drawn
                .parts
                .iter()
                .find(|part| part.name.ends_with("_skirt"))
                .expect("skirt");
            assert_eq!(skirt.morph_weights > 0, closed, "{closure:?} vent {vent}");
        }
    }

    #[test]
    fn a_short_hem_follows_both_knees_only_when_requested() {
        let cook = |moving| {
            let garments = workshop()
                .with_moving_hems(moving)
                .cook_garments(&CharacterSpec::default(), &OutfitPreset::Commoner.build())
                .expect("cut the tunic");
            let torso = garments
                .iter()
                .find(|g| g.slot == "torso")
                .expect("torso garment");
            let read = CookedGarment::from_bytes(&torso.to_bytes().expect("encode torso"))
                .expect("decode torso");
            let panel = read
                .drawn
                .parts
                .iter()
                .find(|part| part.name.ends_with("_skirt"))
                .expect("hem");
            let mesh = &read.drawn.meshes[panel.mesh as usize];
            assert_eq!(usize::from(panel.morph_weights), mesh.morphs.len());
            for m in &mesh.morphs {
                assert!(m.positions.iter().flatten().all(|v| v.is_finite()));
                assert!(m.positions.iter().flatten().any(|v| v.abs() > 0.001));
            }
            (
                read.fits,
                mesh.morphs
                    .iter()
                    .map(|m| m.name.clone())
                    .collect::<Vec<_>>(),
            )
        };
        let (off, names) = cook(false);
        assert_eq!(names, Vec::<String>::new());
        let (on, names) = cook(true);
        assert_eq!(off, on);
        assert_eq!(names, ashlar_people_anim::HemLift::NAMES);
    }

    #[test]
    fn a_wardrobe_cooks_to_a_garment_a_slot_that_fits_the_body_and_covers_what_it_did() {
        let wardrobe = OutfitPreset::Gambeson.build();
        let garments = garments(&wardrobe);
        let fit = body().fit();
        let slots: Vec<&str> = garments.iter().map(|g| g.slot.as_str()).collect();
        assert_eq!(slots, ["legs", "torso", "footwear", "belt"]);
        for pair in garments.windows(2) {
            assert!(pair[0].layer_order < pair[1].layer_order);
        }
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

    /// `decoded` against `original` as the container's mesh codec promises: every vertex
    /// stream exact, the triangles in the same order with each one's corners in the same
    /// winding, and each shape's deltas within half a step of its sixteen-bit quantisation
    /// (deltas under the codec's threshold are not stored).
    fn assert_mesh_round_trips(decoded: &CookedMesh, original: &CookedMesh) {
        assert_eq!(decoded.positions, original.positions);
        assert_eq!(decoded.normals, original.normals);
        assert_eq!(decoded.tangents, original.tangents);
        assert_eq!(decoded.uvs, original.uvs);
        assert_eq!(decoded.colors, original.colors);
        assert_eq!(decoded.joint_indices, original.joint_indices);
        assert_eq!(decoded.joint_weights, original.joint_weights);
        assert_eq!(decoded.indices.len(), original.indices.len());
        let rotated = |[a, b, c]: [u32; 3]| [[a, b, c], [b, c, a], [c, a, b]];
        for (got, want) in decoded
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .zip(original.indices.as_chunks::<3>().0)
        {
            assert!(rotated(*want).contains(got), "{got:?} is not {want:?}");
        }
        assert_eq!(decoded.morphs.len(), original.morphs.len());
        for (got, want) in decoded.morphs.iter().zip(&original.morphs) {
            assert_eq!(got.name, want.name);
            let peak = |values: &[[f32; 3]]| {
                values
                    .iter()
                    .flatten()
                    .fold(0.0_f32, |peak, value| peak.max(value.abs()))
            };
            for (decoded, original, floor) in [
                (&got.positions, &want.positions, 1e-6),
                (&got.normals, &want.normals, 1e-5),
            ] {
                let step = peak(original) / 32_767.0;
                assert_eq!(decoded.len(), original.len(), "{}", want.name);
                for (a, b) in decoded.iter().flatten().zip(original.iter().flatten()) {
                    let off = (a - b).abs();
                    assert!(
                        off <= step * 0.5 + 1e-9 || (b.abs() <= floor && *a == 0.0),
                        "`{}` moved {off} past a step of {step}",
                        want.name
                    );
                }
            }
        }
    }

    fn assert_drawn_round_trips(decoded: &CookedDrawn, original: &CookedDrawn) {
        assert_eq!(decoded.parts, original.parts);
        assert_eq!(decoded.materials, original.materials);
        assert_eq!(decoded.images, original.images);
        assert_eq!(decoded.meshes.len(), original.meshes.len());
        for (a, b) in decoded.meshes.iter().zip(&original.meshes) {
            assert_mesh_round_trips(a, b);
        }
    }

    fn assert_distant_round_trips(decoded: &[CookedDistant], original: &[CookedDistant]) {
        assert_eq!(decoded.len(), original.len());
        assert!(!original.is_empty(), "street detail cooks far pieces");
        for (a, b) in decoded.iter().zip(original) {
            assert_eq!(a.levels.len(), b.levels.len());
            for (a, b) in a.levels.iter().zip(&b.levels) {
                assert_mesh_round_trips(a, b);
            }
            let strip = |piece: &CookedDistant| CookedDistant {
                levels: Vec::new(),
                ..piece.clone()
            };
            assert_eq!(strip(a), strip(b));
        }
    }

    /// A clip with a bone that turns, one that holds still and one that holds nearly
    /// still, a pelvis that travels and a stride.
    fn clip(bones: usize) -> CookedClip {
        let frames = 9;
        let mut rotations = Vec::new();
        for frame in 0..frames {
            let t = frame as f32 / 8.0;
            for bone in 0..bones {
                rotations.push(
                    match bone % 3 {
                        0 => Quat::from_rotation_y(t * 1.3 + bone as f32 * 0.1),
                        1 => Quat::from_rotation_x(0.4),
                        _ => Quat::from_rotation_z(0.2 + t * 1e-4),
                    }
                    .to_array(),
                );
            }
        }
        CookedClip {
            name: "walk".into(),
            duration: 1.0,
            speed: 1.4,
            looped: true,
            bones: u16::try_from(bones).expect("a skeleton's bones"),
            rotations,
            pelvis_offsets: (0..frames).map(|f| [0.0, 0.01 * f as f32, 0.0]).collect(),
            travel: (0..frames).map(|f| 0.175 * f as f32).collect(),
            contacts: (0..frames).map(|f| [f < 4, f >= 4]).collect(),
            shapes: Vec::new(),
        }
    }

    /// `decoded` against `original` as the clip codec promises: everything but the
    /// rotations exact, and each rotation within a step of the 48-bit packing, about a
    /// ten-thousandth of a radian, still tracks included.
    fn assert_clip_round_trips(decoded: &CookedClip, original: &CookedClip) {
        assert_eq!(
            (
                &decoded.name,
                decoded.duration,
                decoded.speed,
                decoded.looped,
                decoded.bones
            ),
            (
                &original.name,
                original.duration,
                original.speed,
                original.looped,
                original.bones
            )
        );
        assert_eq!(decoded.pelvis_offsets, original.pelvis_offsets);
        assert_eq!(decoded.travel, original.travel);
        assert_eq!(decoded.contacts, original.contacts);
        assert_eq!(decoded.rotations.len(), original.rotations.len());
        for (a, b) in decoded.rotations.iter().zip(&original.rotations) {
            // Twice the distance between the two, nearest sign: the angle between them,
            // without the error an arc cosine in f32 has next to one.
            let (a4, b4) = (glam::Vec4::from_array(*a), glam::Vec4::from_array(*b));
            let off = 2.0 * (a4 - b4).length().min((a4 + b4).length());
            assert!(off <= 2.5e-4, "{a:?} against {b:?}: {off} rad");
        }
    }

    #[test]
    fn cooked_files_survive_being_written() {
        let mut body = body();
        body.clips.push(clip(body.bones.len()));
        let back =
            CookedBody::from_bytes(&body.to_bytes().expect("body encodes")).expect("body decodes");
        assert_eq!(back.bones, body.bones);
        assert_eq!(back.inverse_bindposes, body.inverse_bindposes);
        assert_eq!(back.sockets, body.sockets);
        assert_eq!(back.envelope_hash, body.envelope_hash);
        assert_eq!(back.fit(), body.fit());
        assert_drawn_round_trips(&back.drawn, &body.drawn);
        assert_distant_round_trips(&back.distant, &body.distant);
        assert_eq!(back.clips.len(), 1);
        assert_clip_round_trips(&back.clips[0], &body.clips[0]);

        let head = head(&stranger(), &[HairClipMode::UnderBrim]);
        let back =
            CookedHead::from_bytes(&head.to_bytes().expect("head encodes")).expect("head decodes");
        assert_eq!(
            (back.fits, back.bones, &back.morph_names),
            (head.fits, head.bones, &head.morph_names)
        );
        assert!(
            head.drawn.meshes.iter().any(|mesh| !mesh.morphs.is_empty()),
            "the head carries shapes"
        );
        assert_drawn_round_trips(&back.drawn, &head.drawn);
        assert_distant_round_trips(&back.distant, &head.distant);

        for garment in garments(&OutfitPreset::Commoner.build()) {
            let back = CookedGarment::from_bytes(&garment.to_bytes().expect("garment encodes"))
                .expect("garment decodes");
            assert_eq!(
                (
                    &back.slot,
                    back.layer_order,
                    back.fits,
                    back.bones,
                    back.covers,
                    back.hair
                ),
                (
                    &garment.slot,
                    garment.layer_order,
                    garment.fits,
                    garment.bones,
                    garment.covers,
                    garment.hair
                )
            );
            assert_drawn_round_trips(&back.drawn, &garment.drawn);
            assert_distant_round_trips(&back.distant, &garment.distant);
        }
    }

    /// The material of the part named `name` in `drawn`, with the maps it names in place
    /// of their indices.
    fn material_of(drawn: &CookedDrawn, name: &str) -> (CookedMaterial, Vec<CookedImage>) {
        let part = drawn
            .parts
            .iter()
            .find(|part| part.name == name)
            .unwrap_or_else(|| panic!("no part `{name}`"));
        let mut material = drawn.materials[part.material as usize].clone();
        let mut maps = Vec::new();
        let base = &mut material.base;
        for texture in [
            &mut base.base_color_texture,
            &mut base.emissive_texture,
            &mut base.metallic_roughness_texture,
            &mut base.normal_map_texture,
            &mut base.occlusion_texture,
        ]
        .into_iter()
        .flatten()
        {
            maps.push(drawn.images[*texture as usize].clone());
            *texture = 0;
        }
        (material, maps)
    }

    #[test]
    fn the_cooked_files_draw_each_part_as_the_preview_does() {
        let workshop = workshop();
        let spec = CharacterSpec::default();
        let wardrobe = OutfitPreset::Gambeson.build();
        let hair = HairStyle::default();
        let equipped = workshop.dress(&spec, &wardrobe).expect("dressed");
        let whole = workshop.drawn_whole(&equipped, hair).expect("drawn");
        let head = workshop
            .cook_head(&spec, &spec, hair, &[])
            .expect("the head cooks");
        let garments = workshop
            .cook_garments(&spec, &wardrobe)
            .expect("the clothes cook");
        let mut compared = 0;
        let cooked = std::iter::once(&head.drawn).chain(garments.iter().map(|g| &g.drawn));
        for drawn in cooked {
            for part in drawn.parts.iter().filter(|part| part.name != HEAD_PIECE) {
                assert_eq!(
                    material_of(drawn, &part.name),
                    material_of(&whole, &part.name),
                    "{}",
                    part.name
                );
                compared += 1;
            }
        }
        assert!(compared > 6, "{compared} parts compared");
        // The head's skin is drawn in the body's maps, so only its values are the
        // preview's.
        let (skin, _) = material_of(&head.drawn, HEAD_PIECE);
        let (whole_skin, _) = material_of(&whole, part_names::BODY);
        assert_eq!(skin.kind, whole_skin.kind);
        assert_eq!(skin.base.reflectance, whole_skin.base.reflectance);
        assert_eq!(skin.base.clearcoat, whole_skin.base.clearcoat);
    }

    #[test]
    fn a_bald_heads_far_skin_is_coloured_from_the_bake_its_near_skin_is_drawn_in() {
        // At street detail the near head is drawn in the body's maps, which are baked
        // with hair, so a bald head's far pieces are coloured from the same bake.
        let skin_colours = |hair: HairStyle| -> Vec<Vec<[f32; 4]>> {
            workshop()
                .cook_head(
                    &CharacterSpec::default(),
                    &CharacterSpec::default(),
                    hair,
                    &[],
                )
                .expect("the head cooks")
                .distant
                .iter()
                .filter(|piece| matches!(piece.shown, Shown::Uncovered(_)))
                .flat_map(|piece| piece.levels.iter().map(|level| level.colors.clone()))
                .collect()
        };
        let bald = skin_colours(HairStyle::Bald);
        assert!(!bald.is_empty(), "the head has far skin");
        let haired = skin_colours(HairStyle::default());
        assert_eq!(bald, haired);
    }

    #[test]
    fn layered_parts_keep_their_authored_triangle_order() {
        let workshop = workshop();
        let equipped = workshop
            .dress(&CharacterSpec::default(), &bare())
            .expect("the bare body");
        let whole = workshop
            .drawn_whole(&equipped, HairStyle::default())
            .expect("drawn");
        let portrait = PortraitMeshes::build(
            &equipped.character,
            &workshop.pack.mesh,
            HairStyle::default(),
            equipped.hair_clip_mode,
        );
        let mut layered: Vec<(&str, &BakedMesh)> = vec![(part_names::EYEBROWS, &portrait.brows)];
        layered.extend(
            portrait
                .lashes
                .as_ref()
                .map(|mesh| (part_names::EYELASHES, mesh)),
        );
        layered.extend(
            portrait
                .hair_cards
                .as_ref()
                .map(|mesh| (part_names::HAIR_CARDS, mesh)),
        );
        layered.extend(
            portrait
                .beard
                .as_ref()
                .map(|mesh| (part_names::BEARD, mesh)),
        );
        assert!(layered.len() >= 2, "{} layered parts", layered.len());
        for (name, authored) in layered {
            let part = whole
                .parts
                .iter()
                .find(|part| part.name == name)
                .expect("the part is drawn");
            assert_eq!(
                whole.meshes[part.mesh as usize].indices, authored.indices,
                "{name}"
            );
        }
    }

    #[test]
    fn a_cook_writes_the_same_bytes_on_one_thread_or_three() {
        let one = workshop();
        let three = workshop().with_threads(std::num::NonZeroUsize::new(3).expect("three"));
        assert_eq!(three.threads().get(), 3);
        let spec = CharacterSpec::default();
        let wardrobe = OutfitPreset::Commoner.build();
        let bytes = |workshop: &PeopleWorkshop| {
            let mut bytes = workshop
                .cook_body(&spec, &[])
                .expect("the body cooks")
                .to_bytes()
                .expect("it encodes");
            for garment in workshop
                .cook_garments(&spec, &wardrobe)
                .expect("the clothes cook")
            {
                bytes.extend(garment.to_bytes().expect("it encodes"));
            }
            bytes
        };
        assert_eq!(bytes(&one), bytes(&three));
    }

    /// The features of every part of the heads `workshop` cooks for three people, after
    /// asserting each part is named for one of its own.
    fn head_features(workshop: &PeopleWorkshop) -> HashSet<ashlar_people::cooked::HeadFeature> {
        let mut bearded = CharacterSpec::default();
        bearded.appearance.beard = ashlar_people::BeardStyle::ShortBeard;
        let mut seen = HashSet::new();
        for spec in [CharacterSpec::default(), bearded, stranger()] {
            let head = workshop
                .cook_head(
                    &CharacterSpec::default(),
                    &spec,
                    HairStyle::default(),
                    &[HairClipMode::UnderBrim, HairClipMode::TuckedUnderHood],
                )
                .expect("the head cooks");
            for part in &head.drawn.parts {
                let feature = ashlar_people::cooked::HeadFeature::named(&part.name);
                assert!(
                    feature.is_some(),
                    "{} has no feature of its own: name it from `part_names` and give it one",
                    part.name
                );
                assert_eq!(part.head_feature(), feature, "{}", part.name);
                seen.extend(feature);
            }
        }
        seen
    }

    #[test]
    fn every_part_a_head_is_cooked_with_is_named_for_its_feature() {
        use ashlar_people::cooked::HeadFeature;
        let seen = head_features(&workshop());
        for feature in [
            HeadFeature::Skin,
            HeadFeature::Brows,
            HeadFeature::Hair,
            HeadFeature::HairCards,
            HeadFeature::Beard,
            HeadFeature::BeardCards,
        ] {
            assert!(seen.contains(&feature), "{feature:?} in {seen:?}");
        }

        // The synthetic pack has no eyes and no mouth; the canonical pack has both.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/people/canonical.bodypack");
        if !path.exists() {
            eprintln!(
                "SKIPPED: {} is not there, so the eyes' and the mouth's names are not checked; \
                 `ashlar-people-packer pack-anny` builds it",
                path.display()
            );
            return;
        }
        let bytes = std::fs::read(&path).expect("canonical.bodypack readable");
        let pack = ashlar_people::decode_body_pack(&bytes).expect("canonical.bodypack decodes");
        let seen = head_features(&PeopleWorkshop::new(pack, workshop().detail()));
        for feature in [
            HeadFeature::Eyes,
            HeadFeature::Lashes,
            HeadFeature::TearLine,
            HeadFeature::Mouth,
        ] {
            assert!(seen.contains(&feature), "{feature:?} in {seen:?}");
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

    fn canonical_pos_tri(positions: &[[f32; 3]], tri: [u32; 3]) -> [[u32; 3]; 3] {
        let [a, b, c] = tri.map(|i| positions[i as usize].map(f32::to_bits));
        if a <= b && a <= c {
            [a, b, c]
        } else if b <= c {
            [b, c, a]
        } else {
            [c, a, b]
        }
    }

    fn assert_skin_split_matches_regions(
        pack: &ashlar_people::BodyPack,
        spec: &CharacterSpec,
        body: &CookedBody,
        head: &CookedHead,
    ) {
        let whole = generate_character(pack, spec, BodyRegionMask::NONE).expect("bare body");
        let whole_positions: Vec<[f32; 3]> = whole
            .body_mesh
            .positions
            .iter()
            .map(Vec3::to_array)
            .collect();
        let expected_for = |mask: BodyRegionMask| -> Vec<[[u32; 3]; 3]> {
            let mut tris: Vec<[[u32; 3]; 3]> = whole
                .body_mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .zip(&whole.body_regions)
                .filter(|(_, region)| mask.contains(**region))
                .map(|(&tri, _)| canonical_pos_tri(&whole_positions, tri))
                .collect();
            tris.sort_unstable();
            tris
        };
        let actual_of = |mesh: &CookedMesh| -> Vec<[[u32; 3]; 3]> {
            let mut tris: Vec<[[u32; 3]; 3]> = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&tri| canonical_pos_tri(&mesh.positions, tri))
                .collect();
            tris.sort_unstable();
            tris
        };

        let head_part = skin(&head.drawn)
            .into_iter()
            .find(|p| p.name == HEAD_PIECE)
            .expect("head skin piece");
        let head_mesh = &head.drawn.meshes[head_part.mesh as usize];
        assert_eq!(
            actual_of(head_mesh),
            expected_for(BodyRegionMask::HEAD_AND_NECK),
            "human_head triangles must match HEAD_AND_NECK regions exactly"
        );

        for part in skin(&body.drawn) {
            let Shown::Uncovered(mask) = part.shown else {
                panic!("expected Shown::Uncovered on {}", part.name);
            };
            let mesh = &body.drawn.meshes[part.mesh as usize];
            assert_eq!(
                actual_of(mesh),
                expected_for(mask),
                "body skin piece `{}` triangles must match its region mask exactly",
                part.name
            );
        }

        // Distant head skin pieces must stay within the true HEAD_AND_NECK vertical bounds
        // (regression check: scrambled indices used to pull torso/leg vertices into head LODs).
        let head_min_y = head_mesh
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f32::INFINITY, f32::min);
        for piece in &head.distant {
            if matches!(piece.shown, Shown::Uncovered(_)) {
                for level in &piece.levels {
                    for pos in &level.positions {
                        assert!(
                            pos[1] >= head_min_y - 0.02,
                            "distant head skin vertex y={} dropped below neck min_y={head_min_y}",
                            pos[1]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn skin_pieces_and_head_hold_exact_region_triangles_without_scrambling() {
        let pack = build_synthetic_pack();
        let spec = CharacterSpec::default();
        let ws = workshop();
        let body = ws.cook_body(&spec, &[]).expect("body cooks");
        let head = ws
            .cook_head(&spec, &spec, HairStyle::default(), &[])
            .expect("head cooks");
        assert_skin_split_matches_regions(&pack, &spec, &body, &head);
    }

    #[test]
    fn canonical_bodypack_head_has_exact_region_triangles_and_intact_face_morphs() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/people/canonical.bodypack");
        if !path.exists() {
            eprintln!(
                "SKIPPED: {} is not there, so the canonical pack's head is not checked; \
                 `ashlar-people-packer pack-anny` builds it",
                path.display()
            );
            return;
        }
        let bytes = std::fs::read(&path).expect("canonical.bodypack readable");
        let pack = ashlar_people::decode_body_pack(&bytes).expect("canonical.bodypack decodes");
        let spec = CharacterSpec::default();
        let ws = PeopleWorkshop::new(
            pack.clone(),
            PeopleDetail {
                skin: 64,
                eye: 32,
                hair: 32,
                cards: 32,
                garments: 32,
                ..PeopleDetail::STREET
            },
        );
        let body = ws.cook_body(&spec, &[]).expect("canonical body cooks");
        let head = ws
            .cook_head(&spec, &spec, HairStyle::default(), &[])
            .expect("canonical head cooks");
        assert_skin_split_matches_regions(&pack, &spec, &body, &head);

        let head_part = skin(&head.drawn)[0];
        let head_mesh = &head.drawn.meshes[head_part.mesh as usize];
        let min_y = head_mesh
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_y > 1.2,
            "canonical human_head should only contain head/neck vertices, found min_y={min_y}"
        );
        let non_empty_morphs = head_mesh
            .morphs
            .iter()
            .filter(|m| {
                m.positions
                    .iter()
                    .any(|d| d[0].abs() > 1e-4 || d[1].abs() > 1e-4 || d[2].abs() > 1e-4)
            })
            .count();
        assert!(
            !head_mesh.morphs.is_empty() && non_empty_morphs == head_mesh.morphs.len(),
            "every retained facial morph must survive cut_skin ({non_empty_morphs} of {})",
            head_mesh.morphs.len()
        );

        // Verify the cheek region has zero open boundary edges after region splitting + round-trip.
        let round_trip =
            CookedHead::from_bytes(&head.to_bytes().expect("head encodes")).expect("head decodes");
        let rt_part = skin(&round_trip.drawn)[0];
        let rt_mesh = &round_trip.drawn.meshes[rt_part.mesh as usize];
        let mut edge_counts: HashMap<([u32; 3], [u32; 3]), usize> = HashMap::new();
        for tri in rt_mesh.indices.as_chunks::<3>().0 {
            let p = tri.map(|i| rt_mesh.positions[i as usize].map(f32::to_bits));
            for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                let key = if a <= b { (a, b) } else { (b, a) };
                *edge_counts.entry(key).or_insert(0) += 1;
            }
        }
        let cheek_open_edges = edge_counts
            .iter()
            .filter(|&((a, b), &count)| {
                if count != 1 {
                    return false;
                }
                let pa = a.map(f32::from_bits);
                let pb = b.map(f32::from_bits);
                let mid = [
                    f32::midpoint(pa[0], pb[0]),
                    f32::midpoint(pa[1], pb[1]),
                    f32::midpoint(pa[2], pb[2]),
                ];
                // Cheek band: above neck seam, below eye sockets, lateral to mouth.
                mid[1] > min_y + 0.08
                    && mid[1] < min_y + 0.24
                    && mid[0].abs() > 0.035
                    && mid[2] > 0.0
            })
            .count();
        assert_eq!(
            cheek_open_edges, 0,
            "cooked human_head must have zero open boundary edges on the cheeks"
        );
    }
}
