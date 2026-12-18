//! What each part of a person is drawn with: its mesh, its maps and its material.
//!
//! This is the one place the look of a person is written down. The cook cuts what it
//! builds into files, and the studio's live preview spawns it as it is
//! ([`PeopleWorkshop::drawn_whole`]), so the look-dev a studio shows is the person a game
//! loads.

use ashlar_people::{
    BakedMesh, BodyRegion, BodyRegionMask, MaterialBinding, PackAlpha, PackPart, Recolor,
    SPECIES_PART_KEY,
    cooked::{
        CookedAlpha, CookedAttach, CookedDrawn, CookedImage, CookedMaterial, CookedMesh,
        CookedMorph, CookedPart, CookedStandard, HAIR_MADE_ELSEWHERE, MaterialKind, PartRole,
        Shown, part_names,
    },
};
use ashlar_people_skin::{
    HairStyle, IRIS_RADIUS_UV, PortraitMeshes, SkinBakeOptions, generate_beard_card_planes,
    generate_beard_texture, generate_eye_planes, generate_eyebrow_texture,
    generate_eyelash_texture, generate_hair_card_planes, generate_hair_textures,
    generate_skin_planes_cached,
};
use ashlar_people_wardrobe::{EquippedCharacter, FittedAttachment};
use glam::Vec3;

use crate::{
    CookError, PeopleWorkshop,
    maps::{
        CUTOUT_ALPHA, TextureRole, TextureWrap, card_planes_to_cooked, planes_to_cooked_pbr,
        planes_to_cooked_pbr_at, rgba_to_cooked, srgb_channel_to_linear,
    },
};

/// Share of the light outside that reaches the front of the teeth.
const MOUTH_INTERIOR_LIGHT: f32 = 0.5;
/// How far into the mouth light falls off, in metres.
const MOUTH_DEPTH_M: f32 = 0.012;
/// Deep mouth tint relative to the light outside.
const MOUTH_WALLS: [f32; 3] = [1.0, 0.6, 0.55];

/// The side of the maps of a rigid attachment, a weapon or a shield.
const ATTACHMENT_MAPS: u32 = 256;

/// Whether a mesh's triangles may be reordered for the vertex cache.
///
/// A part drawn with blending or hashed alpha in layers over itself (the brows, the
/// lashes, the beard's shell, the cards) is drawn in the order it was authored in, which
/// puts its inner layers first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    /// Reorder for the post-transform vertex cache.
    Cache,
    /// Keep the authored triangle order.
    Authored,
}

impl PeopleWorkshop {
    /// The whole of `equipped` as one drawn set, for a live preview: the skin uncut with
    /// all its shapes, the face's parts, the hair `hair` cut as the wardrobe clips it,
    /// every garment and every rigid attachment. Simulated cloth is in it as skinned
    /// meshes; a preview that simulates it replaces those by name.
    ///
    /// The parts are named and drawn as the cooked files' are, from the same code.
    ///
    /// # Errors
    ///
    /// [`CookError::Part`] for a garment whose material does not bake.
    pub fn drawn_whole(
        &self,
        equipped: &EquippedCharacter,
        hair: HairStyle,
    ) -> Result<CookedDrawn, CookError> {
        let mut drawn = CookedDrawn::default();
        self.push_body_skin(&mut drawn, equipped, true, hair == HairStyle::Bald);
        self.push_mouth_aux(&mut drawn, equipped);
        let portrait = PortraitMeshes::build(
            &equipped.character,
            &self.pack.mesh,
            hair,
            equipped.hair_clip_mode,
        );
        self.push_portrait_parts(&mut drawn, equipped, &portrait);
        let mut baked = Baked::new();
        self.push_equipment(&mut drawn, &mut baked, equipped)?;
        for attachment in &equipped.rigid_attachments {
            self.push_attachment(&mut drawn, &mut baked, attachment)?;
        }
        Ok(drawn)
    }

    pub(crate) fn push_body_skin(
        &self,
        drawn: &mut CookedDrawn,
        equipped: &EquippedCharacter,
        bake_maps: bool,
        bald: bool,
    ) {
        let spec = &equipped.character.spec;
        let look = &spec.appearance;
        // The skin keeps its triangle order until it is cut into pieces by region, which
        // reads `body_regions` triangle by triangle; each piece is reordered after.
        let mesh_i = push_mesh(drawn, &equipped.character.body_mesh, None, Order::Authored);
        let mut base = if bake_maps {
            let planes = generate_skin_planes_cached(
                &self.skin_cache,
                look,
                equipped.character.eyes,
                &SkinBakeOptions {
                    age_years: spec.phenotype.age,
                    bald,
                    detail_layers: Vec::new(),
                    threads: self.threads,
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
            fallback_standard(&equipped.character.body_mesh.material)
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
            name: part_names::BODY.into(),
            mesh: mesh_i,
            material: mat_i,
            attach: CookedAttach::Skin,
            casts_shadows: self.part_casts_shadows(part_names::BODY, true),
            visible_to: None,
            morph_weights: count16(equipped.character.body_mesh.morph_targets.len()),
            role: PartRole::Body,
            shown: Shown::Always,
        });
    }

    pub(crate) fn push_mouth_aux(&self, drawn: &mut CookedDrawn, equipped: &EquippedCharacter) {
        // A part a species grows, such as a tusk, is outside the mouth and lit as it is.
        let outside = |aux: &BakedMesh| aux.material.material.starts_with(SPECIES_PART_KEY);
        let mouth_front = equipped
            .character
            .aux_meshes
            .iter()
            .filter(|aux| !outside(aux))
            .flat_map(|aux| &aux.positions)
            .map(|p| p.z)
            .fold(f32::NEG_INFINITY, f32::max);
        for aux in &equipped.character.aux_meshes {
            if aux.positions.is_empty() || aux.indices.is_empty() {
                continue;
            }
            let (mesh_i, base) = if outside(aux) {
                let mesh_i = push_mesh(drawn, aux, None, Order::Cache);
                (mesh_i, fallback_standard(&aux.material))
            } else {
                let colors = mouth_shade(aux, mouth_front);
                let mesh_i = push_mesh(drawn, aux, Some(colors), Order::Cache);
                let mut base = fallback_standard(&aux.material);
                base.base_color = [
                    base.base_color[0] * MOUTH_INTERIOR_LIGHT,
                    base.base_color[1] * MOUTH_INTERIOR_LIGHT,
                    base.base_color[2] * MOUTH_INTERIOR_LIGHT,
                    1.0,
                ];
                base.clearcoat = 0.0;
                base.reflectance = 0.15;
                (mesh_i, base)
            };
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
                morph_weights: count16(aux.morph_targets.len()),
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }
    }

    /// The eyes, lashes, tear line, brows, hair and beard of `portrait`; answers the
    /// materials of the hair's shell and of its cards, for the other cuts of the hair to
    /// be drawn in.
    #[allow(
        clippy::too_many_lines,
        reason = "one block a part of the face, each its mesh, maps and material"
    )]
    pub(crate) fn push_portrait_parts(
        &self,
        drawn: &mut CookedDrawn,
        equipped: &EquippedCharacter,
        portrait: &PortraitMeshes,
    ) -> (Option<u32>, Option<u32>) {
        let look = &equipped.character.spec.appearance;
        let detail = self.detail;

        if let Some(eye_mesh) = &portrait.eyes {
            let planes = generate_eye_planes(look, detail.eye);
            let (map, _, _) = planes_to_cooked_pbr(&planes, TextureWrap::CLAMP);
            let tex_i = push_image(drawn, map);
            let mesh_i = push_mesh(drawn, eye_mesh, None, Order::Cache);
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
                name: part_names::EYES.into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows(part_names::EYES, true),
                visible_to: None,
                morph_weights: 0,
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        if let Some(lash_mesh) = &portrait.lashes {
            let map = generate_eyelash_texture(look, detail.hair);
            let tex_i = push_image(
                drawn,
                rgba_to_cooked(&map, TextureRole::Cutout, TextureWrap::CLAMP),
            );
            let mesh_i = push_mesh(drawn, lash_mesh, None, Order::Authored);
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
                name: part_names::EYELASHES.into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: false,
                visible_to: None,
                morph_weights: count16(lash_mesh.morph_targets.len()),
                role: PartRole::Lashes,
                shown: Shown::Always,
            });
        }

        if let Some(tear_mesh) = &portrait.tears {
            let mesh_i = push_mesh(drawn, tear_mesh, None, Order::Authored);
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
                name: part_names::TEAR_LINE.into(),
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

        {
            let map = generate_eyebrow_texture(look, detail.hair);
            let tex_i = push_image(
                drawn,
                rgba_to_cooked(&map, TextureRole::Color, TextureWrap::CLAMP),
            );
            let mesh_i = push_mesh(drawn, &portrait.brows, None, Order::Authored);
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
                name: part_names::EYEBROWS.into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: false,
                visible_to: None,
                morph_weights: count16(portrait.brows.morph_targets.len()),
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        // The hair's pigment, and the specular tint it gives the highlight. The cards'
        // edges dissolve with hashed alpha (the tint's fourth channel).
        let raw_hair =
            Vec3::from_array(look.hair_color).clamp(Vec3::splat(0.02), Vec3::splat(0.95));
        let hair_lin = Vec3::new(
            raw_hair.x.powf(2.15),
            raw_hair.y.powf(2.15),
            raw_hair.z.powf(2.15),
        );
        let hair_spec = hair_highlight(hair_lin);
        let soft_edges = 1.0_f32;
        let hair_tint = [hair_lin.x, hair_lin.y, hair_lin.z, soft_edges];

        let mut hair_mat_idx = None;
        if let Some(hair_mesh) = &portrait.hair {
            let maps = generate_hair_textures(look, detail.hair);
            let alb_i = push_image(
                drawn,
                rgba_to_cooked(&maps.albedo, TextureRole::Color, TextureWrap::REPEAT_U),
            );
            let norm_i = push_image(
                drawn,
                rgba_to_cooked(&maps.normal, TextureRole::Normal, TextureWrap::REPEAT_U),
            );
            let mesh_i = push_mesh(drawn, hair_mesh, None, Order::Cache);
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
                name: part_names::HAIR.into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows(part_names::HAIR, true),
                visible_to: None,
                morph_weights: 0,
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        let mut hair_cards_mat_idx = None;
        if let Some(cards_mesh) = &portrait.hair_cards {
            let planes = generate_hair_card_planes(look, detail.cards);
            let (alb, norm) = card_planes_to_cooked(&planes, TextureWrap::CLAMP);
            let alb_i = push_image(drawn, alb);
            let norm_i = push_image(drawn, norm);
            let mesh_i = push_mesh(drawn, cards_mesh, None, Order::Authored);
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
                name: part_names::HAIR_CARDS.into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows(part_names::HAIR_CARDS, true),
                visible_to: None,
                morph_weights: 0,
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        if let Some(beard_mesh) = &portrait.beard {
            let maps = generate_beard_texture(look, detail.hair);
            let alb_i = push_image(
                drawn,
                rgba_to_cooked(&maps.albedo, TextureRole::Color, TextureWrap::REPEAT_U),
            );
            let norm_i = push_image(
                drawn,
                rgba_to_cooked(&maps.normal, TextureRole::Normal, TextureWrap::REPEAT_U),
            );
            let mesh_i = push_mesh(drawn, beard_mesh, None, Order::Authored);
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
                name: part_names::BEARD.into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows(part_names::BEARD, true),
                visible_to: None,
                morph_weights: count16(beard_mesh.morph_targets.len()),
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        if let Some(cards_mesh) = &portrait.beard_cards {
            let planes = generate_beard_card_planes(look, detail.cards);
            let (alb, norm) = card_planes_to_cooked(&planes, TextureWrap::CLAMP);
            let alb_i = push_image(drawn, alb);
            let norm_i = push_image(drawn, norm);
            let mesh_i = push_mesh(drawn, cards_mesh, None, Order::Authored);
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
                name: part_names::BEARD_CARDS.into(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: false,
                visible_to: None,
                morph_weights: count16(cards_mesh.morph_targets.len()),
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }

        (hair_mat_idx, hair_cards_mat_idx)
    }

    /// Every skinned garment piece of `equipped`, each material baked once.
    pub(crate) fn push_equipment(
        &self,
        drawn: &mut CookedDrawn,
        baked: &mut Baked,
        equipped: &EquippedCharacter,
    ) -> Result<(), CookError> {
        let size = self.garment_maps();
        for piece in &equipped.skinned_equipment {
            if piece.positions.is_empty() || piece.indices.is_empty() {
                continue;
            }
            let mesh_i = push_mesh(drawn, piece, None, Order::Cache);
            let cooked = &mut drawn.meshes[mesh_i as usize];
            if self.moving_hems && piece.name.ends_with("_skirt") {
                crate::hem::fit(
                    cooked,
                    &equipped.character.skeleton,
                    equipped
                        .simulated_cloth
                        .iter()
                        .any(|cut| cut.mesh_name == piece.name && cut.closed_skirt),
                );
            }
            let morph_weights = count16(cooked.morphs.len());
            let mat_i = self.push_garment_material(drawn, baked, &piece.material, size)?;
            drawn.parts.push(CookedPart {
                name: piece.name.clone(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.part_casts_shadows(&piece.name, true),
                visible_to: None,
                morph_weights,
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }
        Ok(())
    }

    /// A rigid attachment, hung from its bone.
    fn push_attachment(
        &self,
        drawn: &mut CookedDrawn,
        baked: &mut Baked,
        attachment: &FittedAttachment,
    ) -> Result<(), CookError> {
        let mesh = CookedMesh {
            positions: attachment.positions.iter().map(Vec3::to_array).collect(),
            normals: attachment.normals.iter().map(Vec3::to_array).collect(),
            tangents: attachment
                .tangents
                .iter()
                .map(glam::Vec4::to_array)
                .collect(),
            uvs: attachment.uvs.iter().map(glam::Vec2::to_array).collect(),
            colors: Vec::new(),
            joint_indices: Vec::new(),
            joint_weights: Vec::new(),
            indices: attachment.indices.clone(),
            morphs: Vec::new(),
        };
        let mesh_i = u32::try_from(drawn.meshes.len()).unwrap_or(u32::MAX);
        drawn.meshes.push(mesh);
        let mat_i =
            self.push_garment_material(drawn, baked, &attachment.material, ATTACHMENT_MAPS)?;
        drawn.parts.push(CookedPart {
            name: attachment.name.clone(),
            mesh: mesh_i,
            material: mat_i,
            attach: CookedAttach::Bone {
                bone: attachment.parent_bone,
                translation: attachment.bone_local_translation.to_array(),
                rotation: attachment.bone_local_rotation.to_array(),
                scale: [1.0; 3],
            },
            casts_shadows: self.part_casts_shadows(&attachment.name, true),
            visible_to: None,
            morph_weights: 0,
            role: PartRole::Other,
            shown: Shown::Always,
        });
        Ok(())
    }

    /// The side of a garment's maps at this detail.
    const fn garment_maps(&self) -> u32 {
        match self.detail.garments {
            0 => 1024,
            size => size,
        }
    }

    /// The material of `binding` at `size`, baked from its graph the first time it is
    /// asked for in `drawn` and found there after.
    fn push_garment_material(
        &self,
        drawn: &mut CookedDrawn,
        baked: &mut Baked,
        binding: &MaterialBinding,
        size: u32,
    ) -> Result<u32, CookError> {
        if let Some((_, _, index)) = baked
            .iter()
            .find(|(known, side, _)| known == binding && *side == size)
        {
            return Ok(*index);
        }
        let (planes, sheen) = self
            .fabrics
            .synthesize_planes(binding, size, self.threads)
            .map_err(|err| CookError::Part {
                part: binding.material.clone(),
                why: err.to_string(),
            })?;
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
            ..fallback_standard(binding)
        };
        let kind = if sheen > 0.05 {
            MaterialKind::Cloth {
                params: [sheen, 0.0, 0.0, 0.0],
            }
        } else {
            MaterialKind::Standard
        };
        let index = push_material(drawn, CookedMaterial { kind, base });
        baked.push((binding.clone(), size, index));
        Ok(index)
    }
}

/// The garment materials already baked into one drawn set: each binding and map size,
/// with its material's index.
pub(crate) type Baked = Vec<(MaterialBinding, u32, u32)>;

/// A count as the `u16` a part holds it in.
fn count16(count: usize) -> u16 {
    u16::try_from(count).unwrap_or(u16::MAX)
}

/// `mesh` as a cooked mesh, its triangles in `order`, in `colors` or, given none, in the
/// mesh's own.
pub(crate) fn cooked_mesh(
    mesh: &BakedMesh,
    colors: Option<Vec<[f32; 4]>>,
    order: Order,
) -> CookedMesh {
    let positions: Vec<[f32; 3]> = mesh.positions.iter().map(Vec3::to_array).collect();
    let indices = if order == Order::Cache && !mesh.indices.is_empty() && !positions.is_empty() {
        meshopt::optimize_vertex_cache(&mesh.indices, positions.len())
    } else {
        mesh.indices.clone()
    };
    CookedMesh {
        normals: mesh.normals.iter().map(Vec3::to_array).collect(),
        tangents: mesh.tangents.iter().map(glam::Vec4::to_array).collect(),
        uvs: mesh.uvs.iter().map(glam::Vec2::to_array).collect(),
        colors: colors.unwrap_or_else(|| mesh.colors.clone()),
        joint_indices: mesh.joint_indices.clone(),
        joint_weights: mesh.joint_weights.clone(),
        indices,
        morphs: mesh
            .morph_targets
            .iter()
            .map(|target| CookedMorph {
                name: target.name.clone(),
                positions: target.position_deltas.iter().map(Vec3::to_array).collect(),
                normals: target.normal_deltas.iter().map(Vec3::to_array).collect(),
            })
            .collect(),
        positions,
    }
}

pub(crate) fn push_mesh(
    drawn: &mut CookedDrawn,
    mesh: &BakedMesh,
    colors: Option<Vec<[f32; 4]>>,
    order: Order,
) -> u32 {
    let index = u32::try_from(drawn.meshes.len()).unwrap_or(u32::MAX);
    drawn.meshes.push(cooked_mesh(mesh, colors, order));
    index
}

pub(crate) fn push_image(drawn: &mut CookedDrawn, image: CookedImage) -> u32 {
    if let Some(at) = drawn.images.iter().position(|known| *known == image) {
        return u32::try_from(at).unwrap_or(u32::MAX);
    }
    let index = u32::try_from(drawn.images.len()).unwrap_or(u32::MAX);
    drawn.images.push(image);
    index
}

pub(crate) fn push_material(drawn: &mut CookedDrawn, material: CookedMaterial) -> u32 {
    if let Some(at) = drawn.materials.iter().position(|known| *known == material) {
        return u32::try_from(at).unwrap_or(u32::MAX);
    }
    let index = u32::try_from(drawn.materials.len()).unwrap_or(u32::MAX);
    drawn.materials.push(material);
    index
}

/// The standard material's defaults, as Bevy's `StandardMaterial::default()` has them.
#[must_use]
pub fn standard_default() -> CookedStandard {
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

/// The standard material a binding's fallback values describe, with no maps.
#[must_use]
pub fn fallback_standard(binding: &MaterialBinding) -> CookedStandard {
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

fn srgba_to_linear(r: f32, g: f32, b: f32, a: f32) -> [f32; 4] {
    [
        srgb_channel_to_linear(r),
        srgb_channel_to_linear(g),
        srgb_channel_to_linear(b),
        a,
    ]
}

/// The colour of each vertex of a part inside the mouth: darker and warmer the further
/// it is behind `front`, the front of the teeth, and the less it faces out.
#[must_use]
pub fn mouth_shade(part: &BakedMesh, front: f32) -> Vec<[f32; 4]> {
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

/// The size under which a part of a body cooked whole is small, in metres across its
/// longest side: it casts no shadow at a detail without small shadows.
const SMALL_PART_M: f32 = 0.15;

/// A body's `triangles` by the material each is drawn in, `ids` holding a material a
/// triangle, in the order the materials are first met; and which of the lists is the
/// longest.
/// The sets of regions a pack's own skin may be cut in, by the name each is called
/// after: what a garment hides together, as the library's own skin is cut. The head, the
/// chest and the hands are never cut off.
const SKIN_CUTS: [(&str, BodyRegionMask); 6] = [
    (
        "waist",
        BodyRegionMask(BodyRegion::Abdomen.bit().0 | BodyRegion::LowerBack.bit().0),
    ),
    (
        "hips",
        BodyRegionMask(BodyRegionMask::UPPER_LEGS.0 | BodyRegion::Pelvis.bit().0),
    ),
    ("shins", BodyRegionMask::LOWER_LEGS),
    ("feet", BodyRegion::Feet.bit()),
    (
        "shoulders",
        BodyRegionMask(BodyRegion::ShoulderL.bit().0 | BodyRegion::ShoulderR.bit().0),
    ),
    (
        "arms",
        BodyRegionMask(BodyRegion::UpperArmL.bit().0 | BodyRegion::UpperArmR.bit().0),
    ),
];

struct SkinPiece {
    at: usize,
    material: u16,
    cut: Option<(&'static str, BodyRegionMask)>,
    list: Vec<usize>,
}

/// The skin shared by short and long sleeves. A shoulder region often
/// extends all the way to the neck, while an upper arm extends to the
/// elbow. Neither is entirely covered by a short sleeve.
struct SleeveRoot {
    shoulder: Vec3,
    arm: Vec3,
}

impl SleeveRoot {
    fn measure(
        skeleton: &ashlar_people::FittedSkeleton,
        shoulder: &str,
        elbow: &str,
    ) -> Option<Self> {
        let at = |name| {
            skeleton
                .find_standard(name)
                .map(|i| skeleton.bones[usize::from(i)].world_position)
        };
        let shoulder = at(shoulder)?;
        let arm = at(elbow)? - shoulder;
        (arm.length() > 1e-4).then_some(Self { shoulder, arm })
    }

    fn inside(&self, p: Vec3) -> bool {
        let delta = p - self.shoulder;
        let length = self.arm.length_squared();
        p.x * self.shoulder.x > self.shoulder.x.powi(2) * 0.62
            && delta.dot(self.arm) < length * 0.49
            && delta.length_squared() < length * 0.58_f32.powi(2)
    }
}

fn triangles_by_material(ids: &[u16], triangles: usize) -> (Vec<(u16, Vec<usize>)>, usize) {
    let mut by_material: Vec<(u16, Vec<usize>)> = Vec::new();
    for triangle in 0..triangles {
        let material = ids.get(triangle).copied().unwrap_or(0);
        match by_material.iter_mut().find(|(m, _)| *m == material) {
            Some((_, list)) => list.push(triangle),
            None => by_material.push((material, vec![triangle])),
        }
    }
    let largest = by_material
        .iter()
        .enumerate()
        .max_by_key(|(_, (_, list))| list.len())
        .map_or(0, |(at, _)| at);
    (by_material, largest)
}

/// What the pack's own materials are made of while one set is drawn: the image each of
/// the pack's images became in the set, once it is put in, and what the character's dyes
/// do to each material.
struct OwnMaps<'a> {
    face: bool,
    /// The images put in as they are, by their place in the pack.
    images: Vec<Option<u32>>,
    /// The colour maps put in dyed: which image, the colour it was multiplied by and
    /// the dye's shift, as bits, then the image it became and what the dyed map is to
    /// be multiplied by.
    dyed: Vec<((u32, [u32; 6]), (u32, f32))>,
    recolors: &'a [Option<Recolor>],
}

/// Which of a pack's own surfaces are drawn into one set.
#[derive(Clone, Copy)]
pub(crate) enum Own<'a> {
    /// The body: its skin, and every other mesh no part is made of.
    Body {
        /// The names of the parts the body is cooked to wear. Its skin is in the shade
        /// of their hair, and of the hair that is no part's.
        wears: &'a [&'a str],
    },
    /// The head of a pack that says where its head leaves its body: the skin of the head
    /// and the neck, and every other mesh no part is made of that only the head's bones
    /// move, the eyes, the teeth and the lashes. The body is then the rest.
    Head {
        /// The names of the parts the head is cooked to wear, as for the body.
        wears: &'a [&'a str],
    },
    /// One part: the meshes it is made of.
    Part(&'a PackPart),
}

/// Which side of the seam where a head leaves its body a set of a pack's own surfaces
/// is made of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The pack has no such seam, and the body is all of it.
    Whole,
    /// What is below the seam.
    Body,
    /// What is above it.
    Head,
}

impl PeopleWorkshop {
    /// Whether the pack's head is cooked apart from its body, in the pack's own
    /// materials: it says where its head leaves its body, and its skin is in the
    /// humanoid regions, which say what of it is head and neck.
    pub(crate) fn has_own_head(&self) -> bool {
        self.pack.has(ashlar_people::PackAbility::HeadSeam) && self.pack.has_humanoid_regions()
    }

    /// Whether only the head's bones move `mesh`: the neck's, the head's and those under
    /// them, an eye's or the jaw's.
    fn is_of_the_head(mesh: &BakedMesh, bones: &[ashlar_people::eval::FittedBone]) -> bool {
        let mut of_head = vec![false; bones.len()];
        for (at, bone) in bones.iter().enumerate() {
            let above = bone
                .parent
                .is_some_and(|parent| of_head.get(usize::from(parent)) == Some(&true));
            of_head[at] = above
                || matches!(
                    bone.role,
                    Some(ashlar_people::BoneRole::Neck(_) | ashlar_people::BoneRole::Head)
                );
        }
        !mesh.joint_indices.is_empty()
            && mesh
                .joint_indices
                .iter()
                .zip(&mesh.joint_weights)
                .all(|(joints, weights)| {
                    joints.iter().zip(weights).all(|(joint, weight)| {
                        *weight <= 1e-4 || of_head.get(usize::from(*joint)) == Some(&true)
                    })
                })
    }

    /// What `own` asks for of a pack drawn in its own materials (one without
    /// [`PackAbility::GeneratedFace`]). The body is its skin a part a material, the
    /// largest the one that carries the shapes, and its other meshes after, each in its
    /// material. A part is the meshes it is made of. Where the pack's head is cooked
    /// apart ([`Self::has_own_head`]) the head is what of those is above the seam and
    /// the body the rest. Nothing is generated: no skin maps, no mouth, eyes or hair.
    ///
    /// Each set carries the sways that move something in it.
    ///
    /// [`PackAbility::GeneratedFace`]: ashlar_people::PackAbility::GeneratedFace
    pub(crate) fn push_own(
        &self,
        drawn: &mut CookedDrawn,
        equipped: &EquippedCharacter,
        own: Own<'_>,
    ) {
        let character = &equipped.character;
        let recolors = self.pack.recolors(
            &self.pack.dyes_of(&character.spec),
            match own {
                Own::Body { .. } | Own::Head { .. } => None,
                Own::Part(part) => Some(part),
            },
        );
        let side = match own {
            Own::Head { .. } => Side::Head,
            Own::Body { .. } if self.has_own_head() => Side::Body,
            _ => Side::Whole,
        };
        let mut maps = OwnMaps {
            face: side != Side::Body && !matches!(own, Own::Part(_)),
            images: vec![None; self.pack.images.len()],
            dyed: Vec::new(),
            recolors: &recolors,
        };
        let mut swaying = crate::sway::Swaying::new(&self.pack.sways, &character.skeleton.bones);
        if let Own::Body { wears } | Own::Head { wears } = own {
            self.push_own_skin(drawn, equipped, wears, side, &mut maps, &mut swaying);
        }
        for aux in &character.aux_meshes {
            if aux.positions.is_empty() || aux.indices.is_empty() {
                continue;
            }
            let part = self.pack.part_of(&aux.name);
            let ours = match own {
                Own::Body { .. } | Own::Head { .. } => {
                    part.is_none()
                        && match side {
                            Side::Whole => true,
                            Side::Body => !Self::is_of_the_head(aux, &character.skeleton.bones),
                            Side::Head => Self::is_of_the_head(aux, &character.skeleton.bones),
                        }
                }
                Own::Part(wanted) => part.is_some_and(|part| part.name == wanted.name),
            };
            if !ours {
                continue;
            }
            let of_pack = pack_material_index(&aux.material);
            let hair = of_pack.is_some_and(|index| self.is_hair(index));
            let own = of_pack
                .and_then(|index| self.pack.materials.get(index))
                .map(|material| material.name.as_str());
            // A part the cook changes is changed in a copy of its own.
            let changed = (hair || own.is_some_and(|own| swaying.moves(own))).then(|| {
                let mut part = aux.clone();
                if hair {
                    crate::mass::lit_as_a_mass(&mut part);
                }
                if let Some(own) = own {
                    swaying.shape(&mut part, own);
                }
                part
            });
            let aux = changed.as_ref().unwrap_or(aux);
            let mesh_i = push_mesh(drawn, aux, None, Order::Cache);
            let mat_i = match of_pack {
                Some(index) => {
                    self.push_pack_material(drawn, mesh_i, index, &mut maps, equipped, None)
                }
                None => push_material(
                    drawn,
                    CookedMaterial {
                        kind: MaterialKind::Standard,
                        base: fallback_standard(&aux.material),
                    },
                ),
            };
            drawn.parts.push(CookedPart {
                name: aux.name.clone(),
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                casts_shadows: self.own_part_casts_shadows(drawn, mat_i, aux),
                visible_to: None,
                morph_weights: count16(aux.morph_targets.len()),
                role: PartRole::Other,
                shown: Shown::Always,
            });
        }
        drawn.sways = swaying.finish();
    }

    /// The pieces a pack's own skin is cut in beside the rest of it. A pack the wardrobe
    /// can dress is cut in every set of [`SKIN_CUTS`], since any garment may be put on
    /// it. Another is cut in each set that some part of its own hides whole, and a pack
    /// whose skin is in no humanoid regions in none.
    fn own_cuts(&self) -> Vec<(&'static str, BodyRegionMask)> {
        if !self.pack.has_humanoid_regions() {
            return Vec::new();
        }
        let dressed = self.pack.has(ashlar_people::PackAbility::Measures);
        SKIN_CUTS
            .iter()
            .filter(|(_, mask)| {
                dressed
                    || self
                        .pack
                        .parts
                        .iter()
                        .any(|part| part.covers.0 & mask.0 == mask.0)
            })
            .copied()
            .collect()
    }

    fn skin_pieces(
        &self,
        character: &ashlar_people::GeneratedCharacter,
        side: Side,
        by_material: &[(u16, Vec<usize>)],
    ) -> Vec<SkinPiece> {
        let body = &character.body_mesh;
        // Each material's triangles, the rest of it first and then what is cut from it.
        let mut cuts = self.own_cuts();
        let mut roots = Vec::new();
        if self.sleeve_roots
            && side != Side::Head
            && self.pack.has(ashlar_people::PackAbility::Measures)
        {
            for (arm, elbow) in [("upperarm_l", "lowerarm_l"), ("upperarm_r", "lowerarm_r")] {
                roots.extend(SleeveRoot::measure(&character.skeleton, arm, elbow));
            }
        }
        let sleeve = cuts.len();
        if !roots.is_empty() {
            cuts.push(("sleeve_roots", BodyRegionMask::SLEEVE_ROOTS));
        }
        // Assign each triangle once. Requiring all three corners keeps the
        // neckline and cuffs intact even on a coarse mesh.
        let cut_for = |triangle: usize| {
            let region = character.body_regions.get(triangle)?;
            if !roots.is_empty()
                && BodyRegionMask::UPPER_ARMS
                    .union(BodyRegionMask::TORSO)
                    .contains(*region)
                && body.indices[triangle * 3..triangle * 3 + 3]
                    .iter()
                    .all(|i| {
                        roots
                            .iter()
                            .any(|root| root.inside(body.positions[*i as usize]))
                    })
            {
                return Some(sleeve);
            }
            cuts.iter().position(|(_, mask)| mask.contains(*region))
        };
        let mut pieces = Vec::new();
        for (at, &(material, ref triangles)) in by_material.iter().enumerate() {
            let mut groups = vec![Vec::new(); cuts.len() + 1];
            for &triangle in triangles {
                groups[cut_for(triangle).map_or(0, |i| i + 1)].push(triangle);
            }
            for (index, list) in groups.into_iter().enumerate() {
                if !list.is_empty() || cuts.is_empty() {
                    let cut = index.checked_sub(1).map(|i| cuts[i]);
                    pieces.push(SkinPiece {
                        at,
                        material,
                        cut,
                        list,
                    });
                }
            }
        }
        pieces
    }

    /// The skin of a pack's own body on `side` of where its head leaves it: a part a
    /// material of its own mesh, the largest the one that carries the shapes. Where a
    /// part of the pack hides regions of it, those are parts of their own, shown until
    /// something worn covers them. The skin of a body whose head is cooked apart carries
    /// no face, so none of its pieces is the one an expression is set on.
    fn push_own_skin(
        &self,
        drawn: &mut CookedDrawn,
        equipped: &EquippedCharacter,
        wears: &[&str],
        side: Side,
        maps: &mut OwnMaps<'_>,
        swaying: &mut crate::sway::Swaying<'_>,
    ) {
        let character = &equipped.character;
        let body = &character.body_mesh;
        let (all, _) = triangles_by_material(&character.body_material_ids, body.indices.len() / 3);
        // The hair shades the skin under it on either side of the seam.
        let shading = self.hair_of(character, &all, wears).shading();
        let on_side = |triangle: &usize| {
            let of_head = character
                .body_regions
                .get(*triangle)
                .is_some_and(|region| BodyRegionMask::HEAD_AND_NECK.contains(*region));
            match side {
                Side::Whole => true,
                Side::Body => !of_head,
                Side::Head => of_head,
            }
        };
        let by_material: Vec<(u16, Vec<usize>)> = all
            .into_iter()
            .map(|(material, list)| (material, list.into_iter().filter(on_side).collect()))
            .filter(|(_, list): &(u16, Vec<usize>)| !list.is_empty())
            .collect();
        let largest = by_material
            .iter()
            .enumerate()
            .max_by_key(|(_, (_, list))| list.len())
            .map_or(0, |(at, _)| at);
        let pieces = self.skin_pieces(character, side, &by_material);
        for SkinPiece {
            at,
            material,
            cut,
            list,
        } in &pieces
        {
            let mut piece = baked_piece(body, list);
            let index = usize::from(*material);
            let hair = self.is_hair(index);
            if hair {
                crate::mass::lit_as_a_mass(&mut piece);
            }
            // Skin the hair lies close over is in its shade. Skin is the body's own
            // mesh: an eye or a collar near a lock is not the scalp it grows from.
            let shade = shading
                .as_ref()
                .filter(|_| !hair)
                .and_then(|shading| shading.shade(&piece));
            let role = if *at == largest && cut.is_none() && side != Side::Body {
                PartRole::Body
            } else {
                PartRole::Other
            };
            // Each piece keeps the shapes that move it.
            piece.morph_targets.retain(|morph| {
                morph
                    .position_deltas
                    .iter()
                    .any(|delta| delta.length_squared() > 1e-12)
            });
            let own = self.pack.materials.get(index);
            if let Some(own) = own {
                swaying.shape(&mut piece, &own.name);
            }
            let mut name = own.map_or_else(|| "body".to_owned(), |m| format!("body_{}", m.name));
            let shown = cut.map_or(Shown::Always, |cut| {
                name = format!("{name}_{}", cut.0);
                Shown::Uncovered(cut.1)
            });
            let tile = (side == Side::Head)
                .then(|| crate::complexion::Tile::for_head(&self.pack, index, &mut piece.uvs))
                .flatten();
            let mesh_i = push_mesh(drawn, &piece, shade, Order::Cache);
            let mat_i = self.push_pack_material(drawn, mesh_i, index, maps, equipped, tile);
            drawn.parts.push(CookedPart {
                casts_shadows: self.own_part_casts_shadows(drawn, mat_i, &piece),
                name,
                mesh: mesh_i,
                material: mat_i,
                attach: CookedAttach::Skin,
                visible_to: None,
                morph_weights: count16(piece.morph_targets.len()),
                role,
                shown,
            });
        }
    }

    /// The hair of a head made elsewhere on `character`, whose body's triangles are
    /// `by_material`: what of its body and of its other meshes is in a hair material, of
    /// the meshes no part is made of and of the parts `wears` names.
    fn hair_of(
        &self,
        character: &ashlar_people::GeneratedCharacter,
        by_material: &[(u16, Vec<usize>)],
        wears: &[&str],
    ) -> crate::shade::Hair {
        let mut hair = crate::shade::Hair::default();
        for (material, list) in by_material {
            if self.is_hair(usize::from(*material)) {
                hair.add(&character.body_mesh, list.iter().copied());
            }
        }
        for aux in &character.aux_meshes {
            let worn = self
                .pack
                .part_of(&aux.name)
                .is_none_or(|part| wears.contains(&part.name.as_str()));
            if worn && pack_material_index(&aux.material).is_some_and(|index| self.is_hair(index)) {
                hair.add_all(aux);
            }
        }
        hair
    }

    /// Whether the pack's material `index` is the hair of a head made elsewhere.
    fn is_hair(&self, index: usize) -> bool {
        self.pack
            .materials
            .get(index)
            .is_some_and(|material| material.hair)
    }

    /// Whether a part of a body cooked whole casts shadows. The library's parts are told
    /// small from large by their names; a pack's own are named as its source named them,
    /// so one is small by its size: under [`SMALL_PART_M`] across, an eye, a row of teeth,
    /// a pendant. Its hair is not, whatever it is called. A part blended over what is
    /// behind it casts none at any detail: the shadow of a sheet of lashes or of lace is
    /// the sheet's.
    fn own_part_casts_shadows(&self, drawn: &CookedDrawn, material: u32, mesh: &BakedMesh) -> bool {
        let blended = drawn
            .materials
            .get(material as usize)
            .is_some_and(|material| {
                !matches!(
                    material.base.alpha,
                    CookedAlpha::Opaque | CookedAlpha::Mask(_) | CookedAlpha::AlphaToCoverage
                )
            });
        if blended {
            return false;
        }
        if self.detail.small_shadows {
            return true;
        }
        let (low, high) = mesh.positions.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(low, high), at| (low.min(*at), high.max(*at)),
        );
        (high - low).max_element() >= SMALL_PART_M
    }

    /// The pack's material `index` in `drawn`, its maps put in once each: `maps` holds the
    /// image each of the pack's images became.
    /// The colour the pack's `material` is drawn in under the character's dye, and its
    /// colour map. A colour is dyed as it is; a map is dyed texel by texel, and how much
    /// lighter the dye makes it goes to the colour it is multiplied by.
    fn dyed_colour(
        &self,
        drawn: &mut CookedDrawn,
        maps: &mut OwnMaps<'_>,
        material: &ashlar_people::PackMaterial,
        recolor: &Recolor,
        role: TextureRole,
    ) -> ([f32; 4], Option<u32>) {
        let [red, green, blue, alpha] = material.base_color;
        let colour_map = material
            .base_color_map
            .and_then(|slot| Some((slot, self.pack.images.get(slot as usize)?)));
        let Some((slot, image)) = colour_map else {
            let [red, green, blue] = recolor.of([red, green, blue]);
            return ([red, green, blue, alpha], None);
        };
        let [toward_red, toward_green, toward_blue] = recolor.shift;
        let key = (
            slot,
            [red, green, blue, toward_red, toward_green, toward_blue].map(f32::to_bits),
        );
        let known = maps.dyed.iter().find(|(known, _)| *known == key);
        let (at, most) = if let Some((_, known)) = known {
            *known
        } else {
            let (data, most) = dyed_map(image, [red, green, blue], recolor);
            let rgba = ashlar_people_skin::RgbaImage {
                width: image.width,
                height: image.height,
                is_srgb: image.srgb,
                data,
            };
            let at = push_image(drawn, rgba_to_cooked(&rgba, role, wrap_of(image)));
            maps.dyed.push((key, (at, most)));
            (at, most)
        };
        let lit = recolor.gain * most;
        ([lit, lit, lit, alpha], Some(at))
    }

    fn pack_image(
        &self,
        drawn: &mut CookedDrawn,
        maps: &mut OwnMaps<'_>,
        slot: Option<u32>,
        role: TextureRole,
    ) -> Option<u32> {
        let pack = &self.pack;
        let image = pack.images.get(slot? as usize)?;
        let at = maps.images.get_mut(slot? as usize)?;
        if at.is_none() {
            let rgba = ashlar_people_skin::RgbaImage {
                width: image.width,
                height: image.height,
                is_srgb: image.srgb,
                data: image.rgba.clone(),
            };
            *at = Some(push_image(
                drawn,
                rgba_to_cooked(&rgba, role, wrap_of(image)),
            ));
        }
        *at
    }

    fn pack_maps(
        &self,
        drawn: &mut CookedDrawn,
        index: usize,
        maps: &mut OwnMaps<'_>,
        equipped: &EquippedCharacter,
        material: &ashlar_people::PackMaterial,
        tile: Option<crate::complexion::Tile>,
    ) -> ([f32; 4], Option<u32>, Option<u32>, Option<u32>) {
        let pack = &self.pack;
        let color_role = match material.alpha {
            PackAlpha::Mask(_) => TextureRole::Cutout,
            _ => TextureRole::Color,
        };
        let recolor = maps.recolors.get(index).copied().flatten();
        let [red, green, blue, _] = material.base_color;
        if let Some(frame) = material.complexion.filter(|_| maps.face) {
            use crate::complexion::{Channel, Layer};
            let mut layer: Option<Layer> = None;
            let mut tint = material.base_color;
            let mut paint = |slot: Option<u32>, role: TextureRole, channel: Channel| {
                let image = pack.images.get(slot? as usize)?;
                let size = (image.width, image.height);
                if layer.as_ref().is_some_and(|known| known.size() != size) {
                    layer = None;
                }
                let marks = layer.get_or_insert_with(|| {
                    Layer::new(pack, index, frame, &equipped.character.spec, size)
                });
                let data = if let (Channel::Colour, Some(dye)) = (channel, recolor) {
                    let (pixels, most) = dyed_map(image, [red, green, blue], &dye);
                    let light = dye.gain * most;
                    tint = [light, light, light, tint[3]];
                    pixels
                } else {
                    image.rgba.clone()
                };
                let mut rgba = ashlar_people_skin::RgbaImage {
                    width: image.width,
                    height: image.height,
                    is_srgb: image.srgb,
                    data,
                };
                marks.apply(&mut rgba, channel);
                if let Some(tile) = tile {
                    tile.crop(&mut rgba);
                }
                Some(push_image(
                    drawn,
                    rgba_to_cooked(&rgba, role, wrap_of(image)),
                ))
            };
            let colour = paint(material.base_color_map, color_role, Channel::Colour);
            let normal = paint(material.normal_map, TextureRole::Normal, Channel::Normal);
            let rough = paint(
                material.metallic_roughness_map,
                TextureRole::Data,
                Channel::Roughness,
            );
            (tint, colour, normal, rough)
        } else {
            let (dyed, colour) = match recolor {
                None if material.iris.is_some() => {
                    let map =
                        material
                            .iris
                            .zip(material.base_color_map)
                            .and_then(|(place, slot)| {
                                let image = pack.images.get(slot as usize)?;
                                let eye =
                                    crate::iris::paint(image, place, &equipped.character.spec);
                                Some(push_image(
                                    drawn,
                                    rgba_to_cooked(&eye, color_role, wrap_of(image)),
                                ))
                            });
                    (material.base_color, map)
                }
                Some(recolor) => self.dyed_colour(drawn, maps, material, &recolor, color_role),
                None => (
                    material.base_color,
                    self.pack_image(drawn, maps, material.base_color_map, color_role),
                ),
            };
            (
                dyed,
                colour,
                self.pack_image(drawn, maps, material.normal_map, TextureRole::Normal),
                self.pack_image(
                    drawn,
                    maps,
                    material.metallic_roughness_map,
                    TextureRole::Data,
                ),
            )
        }
    }

    fn wet_eye(
        &self,
        mesh: Option<&mut CookedMesh>,
        material: &ashlar_people::PackMaterial,
        base: &CookedStandard,
    ) -> Option<CookedMaterial> {
        let layout = material.iris?;
        let map = self.pack.images.get(material.base_color_map? as usize)?;
        let mesh = mesh.filter(|m| !m.tangents.is_empty())?;
        let uv_transform = crate::iris::cornea(&mut mesh.uvs, map, layout, base.uv_transform)?;
        Some(CookedMaterial {
            kind: MaterialKind::Eye {
                params: [0.007, IRIS_RADIUS_UV, 0., 0.],
            },
            base: CookedStandard {
                uv_transform,
                perceptual_roughness: 0.105,
                ior: 1.336,
                clearcoat: 1.,
                clearcoat_perceptual_roughness: 0.025,
                ..base.clone()
            },
        })
    }

    fn push_pack_material(
        &self,
        drawn: &mut CookedDrawn,
        mesh_index: u32,
        index: usize,
        maps: &mut OwnMaps<'_>,
        equipped: &EquippedCharacter,
        tile: Option<crate::complexion::Tile>,
    ) -> u32 {
        let Some(material) = self.pack.materials.get(index) else {
            return push_material(
                drawn,
                CookedMaterial {
                    kind: MaterialKind::Standard,
                    base: standard_default(),
                },
            );
        };
        let recolor = maps.recolors.get(index).copied().flatten();
        let [red, green, blue, _] = material.base_color;
        let (dyed, base_color_texture, normal_map_texture, metallic_roughness_texture) =
            self.pack_maps(drawn, index, maps, equipped, material, tile);
        // What follows the material's colour, such as the pigment of its hair, follows
        // the dye by as much as it changed the material on average.
        let ratio = recolor.map_or([1.0; 3], |recolor| recolor.ratio);
        let pigment = [red * ratio[0], green * ratio[1], blue * ratio[2]];
        let base = CookedStandard {
            base_color: dyed,
            base_color_texture,
            normal_map_texture,
            metallic_roughness_texture,
            occlusion_texture: self.pack_image(
                drawn,
                maps,
                material.occlusion_map,
                TextureRole::Data,
            ),
            emissive: [
                material.emissive[0],
                material.emissive[1],
                material.emissive[2],
                1.0,
            ],
            emissive_texture: self.pack_image(
                drawn,
                maps,
                material.emissive_map,
                TextureRole::Color,
            ),
            metallic: material.metallic,
            perceptual_roughness: material.roughness,
            alpha: match material.alpha {
                PackAlpha::Opaque => CookedAlpha::Opaque,
                PackAlpha::Mask(cutoff) => CookedAlpha::Mask(cutoff),
                PackAlpha::Blend => CookedAlpha::Blend,
            },
            double_sided: material.double_sided,
            cull: if material.double_sided { 0 } else { 2 },
            uv_transform: material.uv_transform,
            ..standard_default()
        };
        if let Some(eye) = self.wet_eye(drawn.meshes.get_mut(mesh_index as usize), material, &base)
        {
            return push_material(drawn, eye);
        }
        let kind = if material.skin {
            // The skin shader over the pack's own maps; its pores are the maps' own.
            MaterialKind::Skin {
                params: [equipped.character.spec.appearance.melanin, 0.8, 0.6, 0.0],
            }
        } else if material.hair {
            // The hair shader over the pack's own cards. Their roots are as dark as the
            // map has them, and their pigment is the colour they are drawn in: no more
            // than white, however far a dye lightens a dark map, since the pigment is how
            // much light passes through the outer strands.
            let [red, green, blue] = pigment.map(|channel| channel.min(1.0));
            MaterialKind::Hair {
                params: [OWN_HAIR_ANISOTROPY, 0.5, 0.0, 0.2],
                tint: [red, green, blue, HAIR_MADE_ELSEWHERE],
            }
        } else {
            MaterialKind::Standard
        };
        let base = if material.hair {
            // The highlight is stretched across the strands only by a material that asks
            // for it, and it is the pigment's colour, as on hair made here: the standard
            // material's white sheen turns dark hair grey.
            let [red, green, blue] = pigment;
            CookedStandard {
                anisotropy_strength: OWN_HAIR_ANISOTROPY,
                reflectance: 0.4,
                specular_tint: hair_highlight(Vec3::new(red, green, blue)),
                ..base
            }
        } else {
            base
        };
        push_material(drawn, CookedMaterial { kind, base })
    }
}

/// How a pack's image repeats.
fn wrap_of(image: &ashlar_people::PackImage) -> crate::maps::TextureWrap {
    crate::maps::TextureWrap {
        repeat_u: image.repeat_u,
        repeat_v: image.repeat_v,
    }
}

/// Linear light as a byte of sRGB, through a table as fine as the darkest steps of sRGB.
static WRITTEN: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
    (0..=u16::MAX)
        .map(|at| crate::maps::linear_to_srgb(f32::from(at) / f32::from(u16::MAX)))
        .collect()
});

/// The texels of the colour map `image` dyed by `recolor`, and what the dyed map is to
/// be multiplied by: each texel times `factor`, the colour the material multiplies its
/// map by, in the tint the dye asks for and as light as it was, then all of them divided
/// by the most any channel came to, so the lightest fills the map's range. How much
/// lighter the dye makes the material is left to the colour the map is multiplied by,
/// so a dark map dyed pale keeps the steps it was painted in.
fn dyed_map(
    image: &ashlar_people::PackImage,
    factor: [f32; 3],
    recolor: &Recolor,
) -> (Vec<u8>, f32) {
    let read = |byte: u8| {
        if image.srgb {
            crate::maps::srgb_to_linear(byte)
        } else {
            f32::from(byte) / 255.0
        }
    };
    let shifted = |texel: &[u8]| {
        recolor.shifted(std::array::from_fn(|channel| {
            read(texel[channel]) * factor[channel]
        }))
    };
    let most = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|texel| shifted(texel))
        .fold(0.0f32, f32::max);
    let mut data = image.rgba.clone();
    if most <= 0.0 {
        // A black map stays black.
        return (data, 1.0);
    }
    let write = |value: f32| {
        let value = (value / most).clamp(0.0, 1.0);
        if image.srgb {
            WRITTEN[(value * f32::from(u16::MAX)).round() as usize]
        } else {
            (value * 255.0).round() as u8
        }
    };
    for texel in data.as_chunks_mut::<4>().0 {
        let colour = shifted(texel);
        for (byte, value) in texel.iter_mut().zip(colour) {
            *byte = write(value);
        }
    }
    (data, most)
}

/// The tint of the highlight on hair of the linear `pigment`: dark hair shines less, and
/// in its own colour.
fn hair_highlight(pigment: Vec3) -> [f32; 4] {
    let tinted = (pigment * 3.0 + Vec3::splat(0.25)).min(Vec3::ONE);
    [tinted.x, tinted.y, tinted.z, 1.0]
}

/// How far the highlight of a pack's own hair is stretched across its strands.
const OWN_HAIR_ANISOTROPY: f32 = 0.7;

/// The index of the pack material a part's binding names, as
/// [`ashlar_people::eval::PACK_MATERIAL_KEY`] writes it.
fn pack_material_index(binding: &MaterialBinding) -> Option<usize> {
    binding
        .material
        .strip_prefix(ashlar_people::eval::PACK_MATERIAL_KEY)?
        .parse()
        .ok()
}

/// `values` at the vertices `old`, or none for a mesh without them.
fn pick<T: Copy>(values: &[T], old: &[usize]) -> Vec<T> {
    if values.is_empty() {
        Vec::new()
    } else {
        old.iter().map(|&i| values[i]).collect()
    }
}

/// The triangles `triangles` of `mesh` as a mesh of their own, with the vertices they use
/// and those vertices' shapes.
fn baked_piece(mesh: &BakedMesh, triangles: &[usize]) -> BakedMesh {
    let mut new_of = vec![u32::MAX; mesh.positions.len()];
    let mut old = Vec::new();
    let mut indices = Vec::with_capacity(triangles.len() * 3);
    for &triangle in triangles {
        for &vertex in &mesh.indices[triangle * 3..triangle * 3 + 3] {
            let slot = &mut new_of[vertex as usize];
            if *slot == u32::MAX {
                *slot = u32::try_from(old.len()).unwrap_or(u32::MAX);
                old.push(vertex as usize);
            }
            indices.push(*slot);
        }
    }
    BakedMesh {
        name: mesh.name.clone(),
        positions: pick(&mesh.positions, &old),
        normals: pick(&mesh.normals, &old),
        tangents: pick(&mesh.tangents, &old),
        uvs: pick(&mesh.uvs, &old),
        indices,
        joint_indices: pick(&mesh.joint_indices, &old),
        joint_weights: pick(&mesh.joint_weights, &old),
        morph_targets: mesh
            .morph_targets
            .iter()
            .map(|morph| ashlar_people::RuntimeMorphTarget {
                name: morph.name.clone(),
                position_deltas: pick(&morph.position_deltas, &old),
                normal_deltas: pick(&morph.normal_deltas, &old),
            })
            .collect(),
        material: mesh.material.clone(),
        colors: pick(&mesh.colors, &old),
    }
}
