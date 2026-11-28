//! Pure Bevy-free offline cooker: directly turns `GeneratedCharacter`, `EquippedCharacter`,
//! `PortraitMeshes`, and `ashlar-material` `Planes` into cooked `.body`, `.head`, `.garment`,
//! and `.motion` assets without spawning a Bevy `World` or performing redundant bakes.

use std::collections::{BTreeMap, HashMap, HashSet};

use ashlar_people::{
    AppearanceSpec, BakedMesh, BodyRegion, BodyRegionMask, CharacterSpec, HairClipMode,
    MaterialBinding,
    cooked::{
        CookedAlpha, CookedAttach, CookedBody, CookedBone, CookedClip, CookedDrawn, CookedGarment,
        CookedHead, CookedImage, CookedMaterial, CookedMesh, CookedMorph, CookedMotionBank,
        CookedPart, CookedSocket, CookedStandard, MaterialKind, PartRole, Shown,
    },
};
use ashlar_people_anim::{self as anim, Clip, Motion, Retarget, Rig, retarget};
use ashlar_people_skin::{
    HairStyle, IRIS_RADIUS_UV, PortraitMeshes, SkinBakeOptions, build_hair_cards_mesh,
    build_procedural_hair_mesh, generate_beard_card_atlas, generate_beard_texture,
    generate_eye_planes, generate_eyebrow_texture, generate_eyelash_texture,
    generate_hair_card_atlas, generate_hair_textures, generate_skin_planes_cached,
};
use ashlar_people_wardrobe::{EquipmentSlot, EquippedCharacter, WardrobeError, WardrobeSpec};
use glam::{Quat, Vec3};
use thiserror::Error;

use crate::{
    PeopleWorkshop,
    distant::{hair_as_cards, part_pieces, skin_pieces},
    maps::{
        CUTOUT_ALPHA, TextureWrap, color_rgba_to_cooked, encoded_to_cooked_image,
        hair_rgba_to_cooked, planes_to_cooked_pbr, planes_to_cooked_pbr_at,
    },
};

/// Every region of the skin.
const ALL_REGIONS: u32 = (1 << 24) - 1;

/// Revision bumped whenever cooked outputs change for identical inputs so caches invalidate.
///
/// Revision 6 fixes skin region splitting (`cut_skin` / `skin_pieces`) by deferring
/// `meshopt::optimize_vertex_cache` until after `body_regions` have been split into per-region
/// pieces, preventing scrambled triangles across the head and body.
pub const COOK_REVISION: u32 = 6;

/// Share of the light outside that reaches the front of the teeth.
const MOUTH_INTERIOR_LIGHT: f32 = 0.5;
/// How far into the mouth light falls off, in metres.
const MOUTH_DEPTH_M: f32 = 0.012;
/// Deep mouth tint relative to exterior light.
const MOUTH_WALLS: [f32; 3] = [1.0, 0.6, 0.55];

/// Parts whose shadows are dropped when `PeopleDetail::small_shadows` is false.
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

/// Whether a part casts shadows under street-detail thin shadows.
#[must_use]
pub fn casts_thin_shadow(name: &str) -> bool {
    !SHADOWLESS.iter().any(|word| name.contains(word))
}

/// Canonical inner-to-outer layer ordering index for each [`EquipmentSlot`].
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

/// The names of the parts that are the hair, cut once per headgear clip mode.
const HAIR_PARTS: [&str; 2] = ["human_hair", "human_hair_cards"];

/// The name of the skin piece for head and neck.
const HEAD_PIECE: &str = "human_head";

/// Skin pieces split by body region so garments can cull covered skin chunks.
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
    (
        "human_body_shoulders",
        BodyRegionMask(BodyRegion::ShoulderL.bit().0 | BodyRegion::ShoulderR.bit().0),
    ),
    (
        "human_body_arms",
        BodyRegionMask(BodyRegion::UpperArmL.bit().0 | BodyRegion::UpperArmR.bit().0),
    ),
];

/// How far off a part of that name is still worth a draw, in metres, or `None` for always.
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

/// Convert an [`ashlar_people_anim::Clip`] to its cooked representation.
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
    }
}

impl PeopleWorkshop {
    /// Cooks a bare body directly in pure Rust: skeleton, inverse bind poses, sockets,
    /// envelope hash, region-split skin below the neck, optional distant skin LODs, and
    /// retargeted clips. Only bakes skin maps (zero wasted portrait/hair bakes).
    ///
    /// # Errors
    ///
    /// Returns [`CookError`] if character generation or skin splitting fails.
    pub fn cook_body(
        &self,
        spec: &CharacterSpec,
        takes: &[(Retarget, &Motion)],
    ) -> Result<CookedBody, CookError> {
        let equipped = self.dress(spec, &bare())?;
        let (bones, inverse_bindposes, sockets, rig) = build_cooked_skeleton(&equipped);
        let envelope_hash = CookedBody::compute_envelope_hash(
            &equipped
                .character
                .body_mesh
                .positions
                .iter()
                .map(Vec3::to_array)
                .collect::<Vec<_>>(),
        );

        let mut drawn = CookedDrawn::default();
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
        drawn =
            drawn.only(|part| matches!(part.shown, Shown::Uncovered(_)) && part.name != HEAD_PIECE);
        self.apply_near_parts(&mut drawn);

        let mut clips = Vec::new();
        if let Some(rig) = &rig {
            for (how, motion) in takes {
                if let Some(clip) = retarget(motion, rig, how) {
                    clips.push(cooked_clip(&clip));
                }
            }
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

    /// Cooks a shared [`CookedMotionBank`] (`.motion`) for a body's skeleton.
    ///
    /// # Errors
    ///
    /// Returns [`CookError`] if character evaluation fails.
    pub fn cook_motion_bank(
        &self,
        spec: &CharacterSpec,
        takes: &[(Retarget, &Motion)],
    ) -> Result<CookedMotionBank, CookError> {
        let equipped = self.dress(spec, &bare())?;
        let (bones, inverse_bindposes, sockets, rig) = build_cooked_skeleton(&equipped);
        let envelope_hash = CookedBody::compute_envelope_hash(
            &equipped
                .character
                .body_mesh
                .positions
                .iter()
                .map(Vec3::to_array)
                .collect::<Vec<_>>(),
        );
        let dummy_body = CookedBody {
            bones: bones.clone(),
            inverse_bindposes,
            sockets,
            envelope_hash,
            drawn: CookedDrawn::default(),
            clips: Vec::new(),
            distant: Vec::new(),
        };
        let mut clips = Vec::new();
        if let Some(rig) = &rig {
            for (how, motion) in takes {
                if let Some(clip) = retarget(motion, rig, how) {
                    clips.push(cooked_clip(&clip));
                }
            }
        }
        Ok(CookedMotionBank {
            fits: dummy_body.fit(),
            bones: bones.into_iter().map(|b| b.name).collect(),
            clips,
        })
    }

    /// Cooks a head directly in pure Rust for `head` fitted onto `body`, with `hair` uncut
    /// and cut for each headgear clip mode in `clips`. Reuses hair materials across clip
    /// modes without re-baking textures or re-evaluating the body.
    ///
    /// # Errors
    ///
    /// Returns [`CookError`] if evaluation or skin splitting fails.
    #[allow(clippy::too_many_lines)]
    pub fn cook_head(
        &self,
        body: &CharacterSpec,
        head: &CharacterSpec,
        hair: HairStyle,
        clips: &[HairClipMode],
    ) -> Result<CookedHead, CookError> {
        let equipped = self.bare_with_head(body, head, &bare())?;
        let (bones, inverse_bindposes, sockets, _) = build_cooked_skeleton(&equipped);
        let envelope_hash = compute_body_envelope_for_fit(self, body, head, &equipped)?;
        let fits = CookedBody {
            bones: bones.clone(),
            inverse_bindposes: inverse_bindposes.clone(),
            sockets,
            envelope_hash,
            drawn: CookedDrawn::default(),
            clips: Vec::new(),
            distant: Vec::new(),
        }
        .fit();

        let bake_skin_maps = self.detail.head_maps || self.detail.distant;
        let mut whole = CookedDrawn::default();
        self.push_body_skin(
            &mut whole,
            &equipped,
            bake_skin_maps,
            hair == HairStyle::Bald,
        );

        // Build portrait meshes (eyes, lashes, tears, brows, hair, hair_cards, beard, beard_cards)
        // and mouth aux meshes directly.
        self.push_mouth_aux(&mut whole, &equipped);
        let portrait = PortraitMeshes::build(
            &equipped.character,
            &self.pack.mesh,
            hair,
            HairClipMode::Full,
        );
        let (hair_mat_idx, hair_cards_mat_idx) =
            self.push_portrait_parts(&mut whole, &equipped, &portrait);

        // Distant head skin pieces (sampled from the head's own skin maps when distant is on).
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
            far.extend(part_pieces(&whole, &inverse_bindposes, |_| true, None));
        }

        // Adjust the head skin material: draw with the body's maps (or own color map for close-up).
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

        // Additional headgear hair clip cuts: build ONLY hair meshes and share the baked
        // hair/hair-card materials & textures directly (zero re-bake!).
        let mut unique_clips = clips.to_vec();
        unique_clips.sort_unstable();
        unique_clips.dedup();
        for clip in unique_clips {
            if clip == HairClipMode::Full {
                continue;
            }
            let mut cut_drawn = CookedDrawn::default();
            let spec = &equipped.character.spec;
            let pos = &equipped.character.deformed_canonical_positions;
            let skel = &equipped.character.skeleton;
            let look = &spec.appearance;
            if let Some(hair_mesh) =
                build_procedural_hair_mesh(hair, clip, &self.pack.mesh, pos, skel, look, spec.seed)
                && let Some(mat_idx) = hair_mat_idx
            {
                let mat = whole.materials[mat_idx as usize].clone();
                let mut cloned_drawn = extract_single_material(&whole, mat);
                let mesh_i = push_mesh(&mut cloned_drawn, &hair_mesh, None);
                cloned_drawn.parts.push(CookedPart {
                    name: "human_hair".into(),
                    mesh: mesh_i,
                    material: 0,
                    attach: CookedAttach::Skin,
                    casts_shadows: self.part_casts_shadows("human_hair", true),
                    visible_to: None,
                    morph_weights: 0,
                    role: PartRole::Other,
                    shown: Shown::Hair(clip),
                });
                cut_drawn.append(cloned_drawn);
            }
            if let Some(cards_mesh) =
                build_hair_cards_mesh(hair, clip, &self.pack.mesh, pos, skel, look, spec.seed)
                && let Some(mat_idx) = hair_cards_mat_idx
            {
                let mat = whole.materials[mat_idx as usize].clone();
                let mut cloned_drawn = extract_single_material(&whole, mat);
                let mesh_i = push_mesh(&mut cloned_drawn, &cards_mesh, None);
                cloned_drawn.parts.push(CookedPart {
                    name: "human_hair_cards".into(),
                    mesh: mesh_i,
                    material: 0,
                    attach: CookedAttach::Skin,
                    casts_shadows: self.part_casts_shadows("human_hair_cards", true),
                    visible_to: None,
                    morph_weights: 0,
                    role: PartRole::Other,
                    shown: Shown::Hair(clip),
                });
                cut_drawn.append(cloned_drawn);
            }
            if self.detail.distant && !cut_drawn.parts.is_empty() {
                far.extend(part_pieces(&cut_drawn, &inverse_bindposes, |_| true, None));
            }
            drawn.append(cut_drawn);
        }

        self.apply_near_parts(&mut drawn);
        hair_as_cards(&mut far, &drawn);

        let morph_names = equipped
            .character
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

    /// Cooks every active slot of `wardrobe` fitted onto `spec` directly in pure Rust.
    /// Each unique `MaterialBinding` is synthesized once via `ashlar-material`.
    ///
    /// # Errors
    ///
    /// Returns [`CookError`] if wardrobe evaluation fails or `detail.cloth` is enabled on
    /// an outfit containing simulated cloth panels.
    pub fn cook_garments(
        &self,
        spec: &CharacterSpec,
        wardrobe: &WardrobeSpec,
    ) -> Result<Vec<CookedGarment>, CookError> {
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
        let bare_body = self.dress(spec, &bare())?;
        let envelope_hash = CookedBody::compute_envelope_hash(
            &bare_body
                .character
                .body_mesh
                .positions
                .iter()
                .map(Vec3::to_array)
                .collect::<Vec<_>>(),
        );
        let fits = CookedBody {
            bones: bones.clone(),
            inverse_bindposes: inverse_bindposes.clone(),
            sockets,
            envelope_hash,
            drawn: CookedDrawn::default(),
            clips: Vec::new(),
            distant: Vec::new(),
        }
        .fit();

        let slots = slots_of(&equipped)?;
        let mut dressed = CookedDrawn::default();
        self.push_equipment(&mut dressed, &equipped);
        self.apply_near_parts(&mut dressed);

        let bone_count = u16::try_from(bones.len()).unwrap_or(u16::MAX);
        let mut garments = Vec::new();
        for worn in &equipped.worn {
            let ours = |part: &CookedPart| slots.get(part.name.as_str()) == Some(&worn.slot);
            let drawn = dressed.only(ours);
            if drawn.parts.is_empty() {
                continue;
            }
            let layer_order = slot_layer_order(worn.slot);
            let distant = if self.detail.distant {
                part_pieces(&dressed, &inverse_bindposes, ours, Some(layer_order))
            } else {
                Vec::new()
            };
            garments.push(CookedGarment {
                slot: format!("{:?}", worn.slot).to_lowercase(),
                layer_order,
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

    fn apply_near_parts(&self, drawn: &mut CookedDrawn) {
        if self.detail.near_parts {
            for part in &mut drawn.parts {
                part.visible_to = near_only(&part.name);
            }
        }
    }

    fn part_casts_shadows(&self, name: &str, default_casts: bool) -> bool {
        default_casts && (self.detail.small_shadows || casts_thin_shadow(name))
    }

    fn push_body_skin(
        &self,
        drawn: &mut CookedDrawn,
        equipped: &EquippedCharacter,
        bake_maps: bool,
        bald: bool,
    ) {
        let spec = &equipped.character.spec;
        let look = &spec.appearance;
        // Keep the original triangle order until `skin_pieces` and `cut_skin` finish zipping
        // `body_mesh.indices` against `equipped.character.body_regions`; `piece_of` optimizes
        // each split skin piece for the vertex cache afterwards.
        let mesh_i = push_mesh_preserving_order(drawn, &equipped.character.body_mesh, None);
        let mut base = if bake_maps {
            let planes = generate_skin_planes_cached(
                &self.skin_cache,
                look,
                equipped.character.eyes,
                &SkinBakeOptions {
                    age_years: spec.phenotype.age,
                    bald,
                    detail_layers: Vec::new(),
                },
                spec.seed,
            );
            let (albedo, normal, orm) = planes_to_cooked_pbr(&planes, TextureWrap::CLAMP);
            let alb_i = push_image(drawn, albedo);
            let norm_i = push_image(drawn, normal);
            let orm_i = push_image(drawn, orm);
            CookedStandard {
                base_color: [1.0; 4],
                base_color_texture: Some(alb_i),
                normal_map_texture: Some(norm_i),
                metallic_roughness_texture: Some(orm_i),
                occlusion_texture: Some(orm_i),
                metallic: 0.0,
                perceptual_roughness: 1.0,
                ior: 1.4,
                ..standard_default()
            }
        } else {
            material_binding_to_cooked_standard(&equipped.character.body_mesh.material)
        };
        base.reflectance = 0.36;
        base.clearcoat = 0.11;
        base.clearcoat_perceptual_roughness = 0.38;
        base.diffuse_transmission = 0.18;
        base.thickness = 0.012;
        let mat_i = push_material(
            drawn,
            CookedMaterial {
                kind: MaterialKind::Skin {
                    params: [look.melanin, 0.8, 0.6, 1.0],
                },
                base,
            },
        );
        drawn.parts.push(CookedPart {
            name: "human_body".into(),
            mesh: mesh_i,
            material: mat_i,
            attach: CookedAttach::Skin,
            casts_shadows: self.part_casts_shadows("human_body", true),
            visible_to: None,
            morph_weights: u16::try_from(equipped.character.body_mesh.morph_targets.len())
                .unwrap_or(u16::MAX),
            role: PartRole::Body,
            shown: Shown::Always,
        });
    }

    fn push_mouth_aux(&self, drawn: &mut CookedDrawn, equipped: &EquippedCharacter) {
        let mouth_front = equipped
            .character
            .aux_meshes
            .iter()
            .flat_map(|aux| &aux.positions)
            .map(|p| p.z)
            .fold(f32::NEG_INFINITY, f32::max);
        for aux in &equipped.character.aux_meshes {
            if aux.positions.is_empty() || aux.indices.is_empty() {
                continue;
            }
            let colors = mouth_shade(aux, mouth_front);
            let mesh_i = push_mesh(drawn, aux, Some(colors));
            let mut base = material_binding_to_cooked_standard(&aux.material);
            base.base_color = [
                base.base_color[0] * MOUTH_INTERIOR_LIGHT,
                base.base_color[1] * MOUTH_INTERIOR_LIGHT,
                base.base_color[2] * MOUTH_INTERIOR_LIGHT,
                1.0,
            ];
            base.clearcoat = 0.0;
            base.reflectance = 0.15;
            let mat_i = push_material(
                drawn,
                CookedMaterial {
                    kind: MaterialKind::Standard,
                    base,
                },
            );
            drawn.parts.push(CookedPart {
                name: aux.name.clone(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows(&aux.name, true),
                visible_to: None,
                morph_weights: u16::try_from(aux.morph_targets.len()).unwrap_or(u16::MAX),
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }
    }

    #[allow(clippy::too_many_lines)]
    fn push_portrait_parts(
        &self,
        drawn: &mut CookedDrawn,
        equipped: &EquippedCharacter,
        portrait: &PortraitMeshes,
    ) -> (Option<u32>, Option<u32>) {
        let look = &equipped.character.spec.appearance;
        let detail = self.detail;

        // Eyes
        if let Some(eye_mesh) = &portrait.eyes {
            let planes = generate_eye_planes(look, detail.eye);
            let set = planes.encode_mips(ashlar_material::bake::Dither::Ordered);
            let tex_i = push_image(
                drawn,
                encoded_to_cooked_image(&set.base_color, set.resolution, TextureWrap::CLAMP),
            );
            let mesh_i = push_mesh(drawn, eye_mesh, None);
            let mat_i = push_material(
                drawn,
                CookedMaterial {
                    kind: MaterialKind::Eye {
                        params: [0.009, IRIS_RADIUS_UV, 0.0, 0.0],
                    },
                    base: CookedStandard {
                        base_color: [1.0; 4],
                        base_color_texture: Some(tex_i),
                        metallic: 0.0,
                        perceptual_roughness: 0.04,
                        ior: 1.336,
                        clearcoat: 1.0,
                        clearcoat_perceptual_roughness: 0.015,
                        ..standard_default()
                    },
                },
            );
            drawn.parts.push(CookedPart {
                name: "human_eyes".into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows("human_eyes", true),
                visible_to: None,
                morph_weights: 0,
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        // Eyelashes
        if let Some(lash_mesh) = &portrait.lashes {
            let lt = generate_eyelash_texture(look, detail.hair);
            let tex_i = push_image(drawn, color_rgba_to_cooked(&lt, true, TextureWrap::CLAMP));
            let mesh_i = push_mesh(drawn, lash_mesh, None);
            let mat_i = push_material(
                drawn,
                CookedMaterial {
                    kind: MaterialKind::Standard,
                    base: CookedStandard {
                        base_color: [1.0; 4],
                        base_color_texture: Some(tex_i),
                        alpha: CookedAlpha::Mask(CUTOUT_ALPHA),
                        double_sided: true,
                        cull: 0,
                        metallic: 0.0,
                        perceptual_roughness: 0.58,
                        ..standard_default()
                    },
                },
            );
            drawn.parts.push(CookedPart {
                name: "human_eyelashes".into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: false,
                visible_to: None,
                morph_weights: u16::try_from(lash_mesh.morph_targets.len()).unwrap_or(u16::MAX),
                role: PartRole::Lashes,
                shown: Shown::Always,
            });
        }

        // Tear meniscus
        if let Some(tear_mesh) = &portrait.tears {
            let mesh_i = push_mesh(drawn, tear_mesh, None);
            let mat_i = push_material(
                drawn,
                CookedMaterial {
                    kind: MaterialKind::Standard,
                    base: CookedStandard {
                        base_color: srgba_to_linear(0.62, 0.28, 0.29, 0.65),
                        alpha: CookedAlpha::Blend,
                        metallic: 0.0,
                        perceptual_roughness: 0.03,
                        ior: 1.336,
                        clearcoat: 1.0,
                        clearcoat_perceptual_roughness: 0.015,
                        ..standard_default()
                    },
                },
            );
            drawn.parts.push(CookedPart {
                name: "human_tear_meniscus".into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: false,
                visible_to: None,
                morph_weights: 0,
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        // Eyebrows
        {
            let bt = generate_eyebrow_texture(look, detail.hair);
            let tex_i = push_image(drawn, color_rgba_to_cooked(&bt, false, TextureWrap::CLAMP));
            let mesh_i = push_mesh(drawn, &portrait.brows, None);
            let mat_i = push_material(
                drawn,
                CookedMaterial {
                    kind: MaterialKind::Standard,
                    base: CookedStandard {
                        base_color: [1.0; 4],
                        base_color_texture: Some(tex_i),
                        alpha: CookedAlpha::Blend,
                        double_sided: true,
                        cull: 0,
                        metallic: 0.0,
                        perceptual_roughness: 0.62,
                        depth_bias: 2.0,
                        ..standard_default()
                    },
                },
            );
            drawn.parts.push(CookedPart {
                name: "human_eyebrows".into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: false,
                visible_to: None,
                morph_weights: u16::try_from(portrait.brows.morph_targets.len())
                    .unwrap_or(u16::MAX),
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        // Hair pigment & specular tint
        let raw_hair =
            Vec3::from_array(look.hair_color).clamp(Vec3::splat(0.02), Vec3::splat(0.95));
        let hair_lin = Vec3::new(
            raw_hair.x.powf(2.15),
            raw_hair.y.powf(2.15),
            raw_hair.z.powf(2.15),
        );
        let tinted = (hair_lin * 3.0 + Vec3::splat(0.25)).min(Vec3::ONE);
        let hair_spec = [tinted.x, tinted.y, tinted.z, 1.0];
        let soft_edges = 1.0_f32;
        let hair_tint = [hair_lin.x, hair_lin.y, hair_lin.z, soft_edges];

        // Sculpted hair volume shell
        let mut hair_mat_idx = None;
        if let Some(hair_mesh) = &portrait.hair {
            let ht = generate_hair_textures(look, detail.hair);
            let (alb, norm) =
                hair_rgba_to_cooked(&ht.albedo, &ht.normal, false, TextureWrap::REPEAT_U);
            let alb_i = push_image(drawn, alb);
            let norm_i = push_image(drawn, norm);
            let mesh_i = push_mesh(drawn, hair_mesh, None);
            let mat_i = push_material(
                drawn,
                CookedMaterial {
                    kind: MaterialKind::Hair {
                        params: [0.8, 0.5, 0.5, 0.4],
                        tint: hair_tint,
                    },
                    base: CookedStandard {
                        base_color: [1.0; 4],
                        base_color_texture: Some(alb_i),
                        normal_map_texture: Some(norm_i),
                        metallic: 0.0,
                        perceptual_roughness: 0.5,
                        reflectance: 0.4,
                        specular_tint: hair_spec,
                        anisotropy_strength: 0.8,
                        ..standard_default()
                    },
                },
            );
            hair_mat_idx = Some(mat_i);
            drawn.parts.push(CookedPart {
                name: "human_hair".into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows("human_hair", true),
                visible_to: None,
                morph_weights: 0,
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        // Hair cards
        let mut hair_cards_mat_idx = None;
        if let Some(cards_mesh) = &portrait.hair_cards {
            let ht = generate_hair_card_atlas(look, detail.cards);
            let (alb, norm) =
                hair_rgba_to_cooked(&ht.albedo, &ht.normal, false, TextureWrap::CLAMP);
            let alb_i = push_image(drawn, alb);
            let norm_i = push_image(drawn, norm);
            let mesh_i = push_mesh(drawn, cards_mesh, None);
            let mat_i = push_material(
                drawn,
                CookedMaterial {
                    kind: MaterialKind::Hair {
                        params: [0.85, 0.7, 0.45, 0.8],
                        tint: hair_tint,
                    },
                    base: CookedStandard {
                        base_color: [1.0; 4],
                        base_color_texture: Some(alb_i),
                        normal_map_texture: Some(norm_i),
                        alpha: CookedAlpha::Mask(CUTOUT_ALPHA),
                        double_sided: true,
                        cull: 0,
                        metallic: 0.0,
                        perceptual_roughness: 0.58,
                        reflectance: 0.4,
                        specular_tint: hair_spec,
                        anisotropy_strength: 0.85,
                        ..standard_default()
                    },
                },
            );
            hair_cards_mat_idx = Some(mat_i);
            drawn.parts.push(CookedPart {
                name: "human_hair_cards".into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows("human_hair_cards", true),
                visible_to: None,
                morph_weights: 0,
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        // Beard volume shell
        if let Some(beard_mesh) = &portrait.beard {
            let bt = generate_beard_texture(look, detail.hair);
            let (alb, norm) =
                hair_rgba_to_cooked(&bt.albedo, &bt.normal, false, TextureWrap::REPEAT_U);
            let alb_i = push_image(drawn, alb);
            let norm_i = push_image(drawn, norm);
            let mesh_i = push_mesh(drawn, beard_mesh, None);
            let mat_i = push_material(
                drawn,
                CookedMaterial {
                    kind: MaterialKind::Hair {
                        params: [0.5, 0.4, 0.3, 0.2],
                        tint: hair_tint,
                    },
                    base: CookedStandard {
                        base_color: [1.0; 4],
                        base_color_texture: Some(alb_i),
                        normal_map_texture: Some(norm_i),
                        alpha: CookedAlpha::Blend,
                        metallic: 0.0,
                        perceptual_roughness: 0.72,
                        reflectance: 0.3,
                        specular_tint: hair_spec,
                        anisotropy_strength: 0.5,
                        ..standard_default()
                    },
                },
            );
            drawn.parts.push(CookedPart {
                name: "human_beard".into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows("human_beard", true),
                visible_to: None,
                morph_weights: u16::try_from(beard_mesh.morph_targets.len()).unwrap_or(u16::MAX),
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        // Beard cards
        if let Some(bc_mesh) = &portrait.beard_cards {
            let bt = generate_beard_card_atlas(look, detail.cards);
            let (alb, norm) =
                hair_rgba_to_cooked(&bt.albedo, &bt.normal, false, TextureWrap::CLAMP);
            let alb_i = push_image(drawn, alb);
            let norm_i = push_image(drawn, norm);
            let mesh_i = push_mesh(drawn, bc_mesh, None);
            let mat_i = push_material(
                drawn,
                CookedMaterial {
                    kind: MaterialKind::Hair {
                        params: [0.6, 0.6, 0.3, 0.4],
                        tint: hair_tint,
                    },
                    base: CookedStandard {
                        base_color: [1.0, 1.0, 1.0, 0.6],
                        base_color_texture: Some(alb_i),
                        normal_map_texture: Some(norm_i),
                        alpha: CookedAlpha::Mask(CUTOUT_ALPHA),
                        double_sided: true,
                        cull: 0,
                        metallic: 0.0,
                        perceptual_roughness: 0.74,
                        reflectance: 0.3,
                        specular_tint: hair_spec,
                        anisotropy_strength: 0.6,
                        ..standard_default()
                    },
                },
            );
            drawn.parts.push(CookedPart {
                name: "human_beard_cards".into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: false,
                visible_to: None,
                morph_weights: u16::try_from(bc_mesh.morph_targets.len()).unwrap_or(u16::MAX),
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        (hair_mat_idx, hair_cards_mat_idx)
    }

    fn push_equipment(&self, drawn: &mut CookedDrawn, equipped: &EquippedCharacter) {
        let garment_size = match self.detail.garments {
            0 => 1024,
            size => size,
        };
        let mut mat_cache: Vec<(MaterialBinding, u32, u32)> = Vec::new();
        let mut bake_mat = |binding: &MaterialBinding, size: u32, drawn: &mut CookedDrawn| -> u32 {
            if let Some((_, _, idx)) = mat_cache
                .iter()
                .find(|(b, res, _)| b == binding && *res == size)
            {
                return *idx;
            }
            let (planes, sheen) = self.fabrics.synthesize_planes(binding, size);
            let wrap = TextureWrap {
                repeat_u: true,
                repeat_v: binding.repeats_v(),
            };
            let (albedo, normal, orm) = planes_to_cooked_pbr_at(&planes, size, wrap);
            let alb_i = push_image(drawn, albedo);
            let norm_i = push_image(drawn, normal);
            let orm_i = push_image(drawn, orm);
            let double_sided = binding.is_double_sided();
            let base = CookedStandard {
                base_color: [1.0; 4],
                base_color_texture: Some(alb_i),
                normal_map_texture: Some(norm_i),
                metallic_roughness_texture: Some(orm_i),
                occlusion_texture: Some(orm_i),
                metallic: 1.0,
                perceptual_roughness: 1.0,
                double_sided,
                cull: if double_sided { 0 } else { 2 },
                uv_transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                ..material_binding_to_cooked_standard(binding)
            };
            let kind = if sheen > 0.05 {
                MaterialKind::Cloth {
                    params: [sheen, 0.0, 0.0, 0.0],
                }
            } else {
                MaterialKind::Standard
            };
            let mat_i = push_material(drawn, CookedMaterial { kind, base });
            mat_cache.push((binding.clone(), size, mat_i));
            mat_i
        };

        for eq in &equipped.skinned_equipment {
            if eq.positions.is_empty() || eq.indices.is_empty() {
                continue;
            }
            let mesh_i = push_mesh(drawn, eq, None);
            let mat_i = bake_mat(&eq.material, garment_size, drawn);
            drawn.parts.push(CookedPart {
                name: eq.name.clone(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows(&eq.name, true),
                visible_to: None,
                morph_weights: u16::try_from(eq.morph_targets.len()).unwrap_or(u16::MAX),
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }
    }
}

/// Extract a self-contained [`CookedDrawn`] containing one material and only the images it
/// references, remapped to indices `0..`.
fn extract_single_material(source: &CookedDrawn, mut mat: CookedMaterial) -> CookedDrawn {
    let mut out = CookedDrawn::default();
    let mut remap = |slot: &mut Option<u32>| {
        if let Some(old) = *slot {
            let new_i = push_image(&mut out, source.images[old as usize].clone());
            *slot = Some(new_i);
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

fn compute_body_envelope_for_fit(
    workshop: &PeopleWorkshop,
    body: &CharacterSpec,
    head: &CharacterSpec,
    equipped: &EquippedCharacter,
) -> Result<u64, CookError> {
    if head == body {
        Ok(CookedBody::compute_envelope_hash(
            &equipped
                .character
                .body_mesh
                .positions
                .iter()
                .map(Vec3::to_array)
                .collect::<Vec<_>>(),
        ))
    } else {
        let base_body = workshop.dress(body, &bare())?;
        Ok(CookedBody::compute_envelope_hash(
            &base_body
                .character
                .body_mesh
                .positions
                .iter()
                .map(Vec3::to_array)
                .collect::<Vec<_>>(),
        ))
    }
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
        })
        .collect();
    let inverse_bindposes = skel
        .inverse_bind_matrices()
        .iter()
        .map(glam::Mat4::to_cols_array)
        .collect();
    let sockets = equipped
        .character
        .sockets
        .sockets
        .iter()
        .map(|(&id, solved)| CookedSocket {
            id,
            bone: solved.parent_bone,
            translation: solved.local_translation.to_array(),
            rotation: solved.local_rotation.to_array(),
        })
        .collect();
    (bones, inverse_bindposes, sockets, rig)
}

/// Convert a [`BakedMesh`] into a [`CookedMesh`], optionally optimizing triangle order for
/// the GPU post-transform vertex cache via `meshopt`.
fn baked_mesh_to_cooked(
    mesh: &BakedMesh,
    colors: Option<Vec<[f32; 4]>>,
    optimize_cache: bool,
) -> CookedMesh {
    let positions: Vec<[f32; 3]> = mesh.positions.iter().map(Vec3::to_array).collect();
    let normals: Vec<[f32; 3]> = mesh.normals.iter().map(Vec3::to_array).collect();
    let tangents: Vec<[f32; 4]> = mesh.tangents.iter().map(glam::Vec4::to_array).collect();
    let uvs: Vec<[f32; 2]> = mesh.uvs.iter().map(glam::Vec2::to_array).collect();
    let indices = if optimize_cache && !mesh.indices.is_empty() && !positions.is_empty() {
        meshopt::optimize_vertex_cache(&mesh.indices, positions.len())
    } else {
        mesh.indices.clone()
    };
    let morphs = mesh
        .morph_targets
        .iter()
        .map(|mt| CookedMorph {
            name: mt.name.clone(),
            positions: mt.position_deltas.iter().map(Vec3::to_array).collect(),
            normals: mt.normal_deltas.iter().map(Vec3::to_array).collect(),
        })
        .collect();
    CookedMesh {
        positions,
        normals,
        tangents,
        uvs,
        colors: colors.unwrap_or_default(),
        joint_indices: mesh.joint_indices.clone(),
        joint_weights: mesh.joint_weights.clone(),
        indices,
        morphs,
    }
}

fn push_mesh(drawn: &mut CookedDrawn, mesh: &BakedMesh, colors: Option<Vec<[f32; 4]>>) -> u32 {
    let idx = u32::try_from(drawn.meshes.len()).unwrap_or(u32::MAX);
    drawn.meshes.push(baked_mesh_to_cooked(mesh, colors, true));
    idx
}

fn push_mesh_preserving_order(
    drawn: &mut CookedDrawn,
    mesh: &BakedMesh,
    colors: Option<Vec<[f32; 4]>>,
) -> u32 {
    let idx = u32::try_from(drawn.meshes.len()).unwrap_or(u32::MAX);
    drawn.meshes.push(baked_mesh_to_cooked(mesh, colors, false));
    idx
}

fn push_image(drawn: &mut CookedDrawn, image: CookedImage) -> u32 {
    if let Some(pos) = drawn.images.iter().position(|existing| *existing == image) {
        return u32::try_from(pos).unwrap_or(u32::MAX);
    }
    let idx = u32::try_from(drawn.images.len()).unwrap_or(u32::MAX);
    drawn.images.push(image);
    idx
}

fn push_material(drawn: &mut CookedDrawn, material: CookedMaterial) -> u32 {
    if let Some(pos) = drawn
        .materials
        .iter()
        .position(|existing| *existing == material)
    {
        return u32::try_from(pos).unwrap_or(u32::MAX);
    }
    let idx = u32::try_from(drawn.materials.len()).unwrap_or(u32::MAX);
    drawn.materials.push(material);
    idx
}

/// Default [`CookedStandard`] matching Bevy's `StandardMaterial::default()`.
#[must_use]
pub(crate) fn standard_default() -> CookedStandard {
    CookedStandard {
        base_color: [1.0, 1.0, 1.0, 1.0],
        base_color_texture: None,
        emissive: [0.0, 0.0, 0.0, 1.0],
        emissive_texture: None,
        perceptual_roughness: 0.5,
        metallic: 0.0,
        metallic_roughness_texture: None,
        reflectance: 0.5,
        specular_tint: [1.0, 1.0, 1.0, 1.0],
        diffuse_transmission: 0.0,
        specular_transmission: 0.0,
        thickness: 0.0,
        ior: 1.5,
        attenuation_distance: f32::INFINITY,
        attenuation_color: [1.0, 1.0, 1.0, 1.0],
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

fn material_binding_to_cooked_standard(binding: &MaterialBinding) -> CookedStandard {
    let fb = binding.fallback;
    CookedStandard {
        base_color: fb.base_color,
        metallic: fb.metallic,
        perceptual_roughness: fb.roughness,
        ior: fb.ior,
        clearcoat: fb.clearcoat,
        clearcoat_perceptual_roughness: fb.clearcoat_roughness,
        ..standard_default()
    }
}

fn srgb_channel_to_linear(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgba_to_linear(r: f32, g: f32, b: f32, a: f32) -> [f32; 4] {
    [
        srgb_channel_to_linear(r),
        srgb_channel_to_linear(g),
        srgb_channel_to_linear(b),
        a,
    ]
}

/// Depth-attenuated warm vertex shading for mouth interior meshes (teeth, tongue).
pub(crate) fn mouth_shade(part: &BakedMesh, front: f32) -> Vec<[f32; 4]> {
    part.positions
        .iter()
        .zip(&part.normals)
        .map(|(p, n)| {
            let deep = (front - p.z).max(0.0);
            let lit = ((-deep / MOUTH_DEPTH_M).exp() * (0.6 + 0.4 * n.z.max(0.0))).clamp(0.04, 1.0);
            let warm = 0.4 + 0.6 * (1.0 - lit);
            let [r, g, b] = MOUTH_WALLS.map(|wall| lit * (1.0 + (wall - 1.0) * warm));
            [r, g, b, 1.0]
        })
        .collect()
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
        hands: ashlar_people_wardrobe::HandStyle::None,
        pouch: None,
        hat: None,
        custom_slots: BTreeMap::new(),
        ..WardrobeSpec::default()
    }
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
        MaterialBinding, PbrFallback, build_synthetic_pack,
        cooked::{CookedBody, CookedGarment},
        generate_character,
    };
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
        assert_eq!(pieces.len(), body.drawn.parts.len());
        assert_eq!(pieces.len(), SKIN_PIECES.len());
        assert!(pieces.iter().all(|part| part.role == PartRole::Other
            && part.morph_weights == 0
            && part.material == pieces[0].material));

        let head = head(&CharacterSpec::default(), &[HairClipMode::UnderBrim]);
        head.check().expect("every index points at something");
        assert_eq!(head.fits, body.fit());
        let face = skin(&head.drawn);
        assert_eq!(face.len(), 1);
        assert_eq!(face[0].name, HEAD_PIECE);
        assert_eq!(face[0].role, PartRole::Body);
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
            whole.body_mesh.indices.len() / 3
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
        assert_eq!(own.base.base_color, body_skin.base.base_color);
        assert_eq!(own.kind, body_skin.kind);
        assert!(theirs.base.base_color[0] < 0.9);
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
    fn a_wardrobe_cooks_to_a_garment_a_slot_with_layer_order() {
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
            garment.check().expect("valid");
            assert_eq!(garment.fits, fit);
            covered = covered.union(garment.covers);
        }
        let equipped = workshop()
            .dress(&CharacterSpec::default(), &wardrobe)
            .expect("dressed");
        assert_eq!(covered, equipped.character.hidden_regions);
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
                assert_ne!(same, garment);
                assert_eq!(same.covers, garment.covers);
            } else {
                assert_eq!(same, garment, "{} changed under the cloak", garment.slot);
            }
        }
        assert!(over.iter().any(|g| g.slot == "cloak"));
    }

    fn assert_same_oriented_triangles(left: &[u32], right: &[u32]) {
        assert_eq!(left.len(), right.len());
        let canon = |tri: &[u32; 3]| -> [u32; 3] {
            let [v0, v1, v2] = *tri;
            if v0 <= v1 && v0 <= v2 {
                [v0, v1, v2]
            } else if v1 <= v2 {
                [v1, v2, v0]
            } else {
                [v2, v0, v1]
            }
        };
        let mut ca: Vec<[u32; 3]> = left.as_chunks::<3>().0.iter().map(canon).collect();
        let mut cb: Vec<[u32; 3]> = right.as_chunks::<3>().0.iter().map(canon).collect();
        ca.sort_unstable();
        cb.sort_unstable();
        assert_eq!(ca, cb, "oriented triangle sets must match exactly");
    }

    fn assert_meshes_equivalent(a: &CookedMesh, b: &CookedMesh) {
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.normals, b.normals);
        assert_eq!(a.tangents, b.tangents);
        assert_eq!(a.uvs, b.uvs);
        assert_eq!(a.colors, b.colors);
        assert_eq!(a.joint_indices, b.joint_indices);
        assert_eq!(a.joint_weights, b.joint_weights);
        assert_same_oriented_triangles(&a.indices, &b.indices);
        assert_eq!(a.morphs.len(), b.morphs.len());
        for (ma, mb) in a.morphs.iter().zip(&b.morphs) {
            assert_eq!(ma.name, mb.name);
            for (pa, pb) in ma.positions.iter().zip(&mb.positions) {
                let err = Vec3::from_array(*pa).distance(Vec3::from_array(*pb));
                assert!(err < 5e-5, "morph `{}` drift {err}", ma.name);
            }
        }
    }

    #[test]
    fn cooked_files_survive_unified_container_round_trip() {
        let body = body();
        let bytes = body.to_bytes().expect("body encodes");
        let back = CookedBody::from_bytes(&bytes).expect("body decodes");
        assert_eq!(back.bones, body.bones);
        assert_eq!(back.inverse_bindposes, body.inverse_bindposes);
        assert_eq!(back.sockets, body.sockets);
        assert_eq!(back.envelope_hash, body.envelope_hash);
        assert_eq!(back.drawn.parts, body.drawn.parts);
        assert_eq!(back.drawn.materials, body.drawn.materials);
        assert_eq!(back.drawn.images, body.drawn.images);
        for (a, b) in back.drawn.meshes.iter().zip(&body.drawn.meshes) {
            assert_meshes_equivalent(a, b);
        }

        let head = head(&stranger(), &[]);
        let bytes = head.to_bytes().expect("head encodes");
        let back = CookedHead::from_bytes(&bytes).expect("head decodes");
        assert_eq!(back.fits, head.fits);
        assert_eq!(back.morph_names, head.morph_names);
        assert_eq!(back.drawn.parts, head.drawn.parts);
        assert_eq!(back.drawn.materials, head.drawn.materials);
        assert_eq!(back.drawn.images, head.drawn.images);
        for (a, b) in back.drawn.meshes.iter().zip(&head.drawn.meshes) {
            assert_meshes_equivalent(a, b);
        }

        for garment in garments(&OutfitPreset::Commoner.build()) {
            let bytes = garment.to_bytes().expect("garment encodes");
            let back = CookedGarment::from_bytes(&bytes).expect("garment decodes");
            assert_eq!(back.slot, garment.slot);
            assert_eq!(back.layer_order, garment.layer_order);
            assert_eq!(back.fits, garment.fits);
            assert_eq!(back.covers, garment.covers);
            assert_eq!(back.hair, garment.hair);
            assert_eq!(back.drawn.parts, garment.drawn.parts);
            assert_eq!(back.drawn.materials, garment.drawn.materials);
            assert_eq!(back.drawn.images, garment.drawn.images);
            for (a, b) in back.drawn.meshes.iter().zip(&garment.drawn.meshes) {
                assert_meshes_equivalent(a, b);
            }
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
