//! Pure-Rust glTF 2.0 (`.glb`) exporter for ashlar's people.
//!
//! Exports a complete [`EquippedCharacter`] — skinned body mesh, `ARKit` runtime
//! morph targets, conforming garments, rigid plate armour, full skeleton node
//! hierarchy, inverse bind matrices, bone-parented rigid socket attachments
//! (weapons/shields), and PBR material bindings — into a single self-contained
//! binary `.glb` file ready for Blender, Godot, Unity, Unreal, Three.js, or Bevy.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
use std::collections::BTreeMap;
use std::io::Cursor;

use ashlar_people::{BakedMesh, MaterialBinding};
use ashlar_people_skin::{MaterialSynthCatalog, RgbaImage, SkinTextureSet};
use ashlar_people_wardrobe::{EquippedCharacter, FittedAttachment};
use glam::{Mat4, Vec2, Vec3, Vec4};
use gltf_json as json;
use json::validation::Checked::Valid;
use json::validation::USize64;
use thiserror::Error;

/// Optional procedural textures and extra anatomical meshes (eyes, hair) to
/// bundle alongside an [`EquippedCharacter`] inside the exported `.glb`.
#[derive(Default)]
pub struct ExportExtras<'a> {
    /// Procedural skin albedo, micro-pore normal, and ORM roughness/AO maps.
    pub skin_textures: Option<&'a SkinTextureSet>,
    /// Procedural eye iris/sclera texture.
    pub eye_texture: Option<&'a RgbaImage>,
    /// Procedural hair-card strand atlas texture (with alpha channel).
    pub hair_texture: Option<&'a RgbaImage>,
    /// Additional skinned anatomical meshes (e.g. eyes, procedural hair).
    pub extra_skinned_meshes: &'a [BakedMesh],
}

/// Errors produced when serializing a character to glTF 2.0.
#[derive(Debug, Error)]
pub enum GltfExportError {
    /// Failed to serialize glTF JSON chunk.
    #[error("failed to serialize glTF JSON: {0}")]
    Json(String),
    /// An equipment material did not bake.
    #[error(transparent)]
    Material(#[from] ashlar_people_skin::FabricError),
}

type TextureIndex = json::Index<json::Texture>;
type PbrMaps = (TextureIndex, TextureIndex, TextureIndex);

struct BinBuilder {
    bytes: Vec<u8>,
    views: Vec<json::buffer::View>,
    accessors: Vec<json::Accessor>,
}

impl BinBuilder {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }

    fn align4(&mut self) {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
    }

    fn push_view(
        &mut self,
        data: &[u8],
        target: Option<json::buffer::Target>,
    ) -> json::Index<json::buffer::View> {
        self.align4();
        let offset = self.bytes.len();
        self.bytes.extend_from_slice(data);
        let idx = self.views.len();
        self.views.push(json::buffer::View {
            buffer: json::Index::new(0),
            byte_length: USize64::from(data.len()),
            byte_offset: Some(USize64::from(offset)),
            byte_stride: None,
            name: None,
            target: target.map(Valid),
            extensions: None,
            extras: None,
        });
        json::Index::new(idx as u32)
    }

    fn push_vec3_accessor(
        &mut self,
        values: &[Vec3],
        target: Option<json::buffer::Target>,
        include_bounds: bool,
    ) -> json::Index<json::Accessor> {
        let mut raw = Vec::with_capacity(values.len() * 12);
        let mut min_v = Vec3::splat(f32::INFINITY);
        let mut max_v = Vec3::splat(f32::NEG_INFINITY);
        for &v in values {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
            raw.extend_from_slice(&v.x.to_le_bytes());
            raw.extend_from_slice(&v.y.to_le_bytes());
            raw.extend_from_slice(&v.z.to_le_bytes());
        }
        let view = self.push_view(&raw, target);
        let (min, max) = if include_bounds && !values.is_empty() {
            (
                Some(json::Value::from(vec![min_v.x, min_v.y, min_v.z])),
                Some(json::Value::from(vec![max_v.x, max_v.y, max_v.z])),
            )
        } else {
            (None, None)
        };
        self.push_accessor(
            view,
            values.len(),
            json::accessor::GenericComponentType(json::accessor::ComponentType::F32),
            json::accessor::Type::Vec3,
            min,
            max,
        )
    }

    fn push_vec4_accessor(
        &mut self,
        values: &[Vec4],
        target: Option<json::buffer::Target>,
    ) -> json::Index<json::Accessor> {
        let mut raw = Vec::with_capacity(values.len() * 16);
        for &v in values {
            raw.extend_from_slice(&v.x.to_le_bytes());
            raw.extend_from_slice(&v.y.to_le_bytes());
            raw.extend_from_slice(&v.z.to_le_bytes());
            raw.extend_from_slice(&v.w.to_le_bytes());
        }
        let view = self.push_view(&raw, target);
        self.push_accessor(
            view,
            values.len(),
            json::accessor::GenericComponentType(json::accessor::ComponentType::F32),
            json::accessor::Type::Vec4,
            None,
            None,
        )
    }

    fn push_vec2_accessor(
        &mut self,
        values: &[Vec2],
        scale: Vec2,
        target: Option<json::buffer::Target>,
    ) -> json::Index<json::Accessor> {
        let mut raw = Vec::with_capacity(values.len() * 8);
        for &uv in values {
            let v = uv * scale;
            raw.extend_from_slice(&v.x.to_le_bytes());
            raw.extend_from_slice(&v.y.to_le_bytes());
        }
        let view = self.push_view(&raw, target);
        self.push_accessor(
            view,
            values.len(),
            json::accessor::GenericComponentType(json::accessor::ComponentType::F32),
            json::accessor::Type::Vec2,
            None,
            None,
        )
    }

    fn push_u16x4_accessor(
        &mut self,
        values: &[[u16; 4]],
        target: Option<json::buffer::Target>,
    ) -> json::Index<json::Accessor> {
        let mut raw = Vec::with_capacity(values.len() * 8);
        for &q in values {
            for c in q {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        let view = self.push_view(&raw, target);
        self.push_accessor(
            view,
            values.len(),
            json::accessor::GenericComponentType(json::accessor::ComponentType::U16),
            json::accessor::Type::Vec4,
            None,
            None,
        )
    }

    fn push_f32x4_accessor(
        &mut self,
        values: &[[f32; 4]],
        target: Option<json::buffer::Target>,
    ) -> json::Index<json::Accessor> {
        let mut raw = Vec::with_capacity(values.len() * 16);
        for &q in values {
            for c in q {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        let view = self.push_view(&raw, target);
        self.push_accessor(
            view,
            values.len(),
            json::accessor::GenericComponentType(json::accessor::ComponentType::F32),
            json::accessor::Type::Vec4,
            None,
            None,
        )
    }

    fn push_indices(
        &mut self,
        indices: &[u32],
        vertex_count: usize,
    ) -> json::Index<json::Accessor> {
        if u16::try_from(vertex_count).is_ok() {
            let mut raw = Vec::with_capacity(indices.len() * 2);
            for &i in indices {
                raw.extend_from_slice(&(i as u16).to_le_bytes());
            }
            let view = self.push_view(&raw, Some(json::buffer::Target::ElementArrayBuffer));
            self.push_accessor(
                view,
                indices.len(),
                json::accessor::GenericComponentType(json::accessor::ComponentType::U16),
                json::accessor::Type::Scalar,
                None,
                None,
            )
        } else {
            let mut raw = Vec::with_capacity(indices.len() * 4);
            for &i in indices {
                raw.extend_from_slice(&i.to_le_bytes());
            }
            let view = self.push_view(&raw, Some(json::buffer::Target::ElementArrayBuffer));
            self.push_accessor(
                view,
                indices.len(),
                json::accessor::GenericComponentType(json::accessor::ComponentType::U32),
                json::accessor::Type::Scalar,
                None,
                None,
            )
        }
    }

    /// Push a sparse glTF 2.0 Vec3 morph target accessor storing only non-zero
    /// vertex deltas (`accessor.sparse`), dramatically shrinking `.glb` size.
    fn push_sparse_vec3_accessor(
        &mut self,
        values: &[Vec3],
        include_bounds: bool,
    ) -> json::Index<json::Accessor> {
        let mut nonzero: Vec<(u32, Vec3)> = Vec::new();
        let mut min_v = Vec3::ZERO;
        let mut max_v = Vec3::ZERO;
        for (i, &v) in values.iter().enumerate() {
            if v.length_squared() > 1e-12 {
                min_v = min_v.min(v);
                max_v = max_v.max(v);
                nonzero.push((i as u32, v));
            }
        }
        // Fall back to dense when >40% of vertices move or zero vertices move.
        if nonzero.is_empty() || nonzero.len() * 5 > values.len() * 2 {
            return self.push_vec3_accessor(
                values,
                Some(json::buffer::Target::ArrayBuffer),
                include_bounds,
            );
        }
        let use_u16 = u16::try_from(values.len()).is_ok();
        let mut idx_raw = Vec::with_capacity(nonzero.len() * if use_u16 { 2 } else { 4 });
        let mut val_raw = Vec::with_capacity(nonzero.len() * 12);
        for &(vi, v) in &nonzero {
            if use_u16 {
                idx_raw.extend_from_slice(&(vi as u16).to_le_bytes());
            } else {
                idx_raw.extend_from_slice(&vi.to_le_bytes());
            }
            val_raw.extend_from_slice(&v.x.to_le_bytes());
            val_raw.extend_from_slice(&v.y.to_le_bytes());
            val_raw.extend_from_slice(&v.z.to_le_bytes());
        }
        let idx_view = self.push_view(&idx_raw, None);
        let val_view = self.push_view(&val_raw, None);
        let (min, max) = if include_bounds {
            (
                Some(json::Value::from(vec![min_v.x, min_v.y, min_v.z])),
                Some(json::Value::from(vec![max_v.x, max_v.y, max_v.z])),
            )
        } else {
            (None, None)
        };
        let acc_idx = self.accessors.len();
        self.accessors.push(json::Accessor {
            buffer_view: None,
            byte_offset: None,
            count: USize64::from(values.len()),
            component_type: Valid(json::accessor::GenericComponentType(
                json::accessor::ComponentType::F32,
            )),
            extensions: None,
            extras: None,
            type_: Valid(json::accessor::Type::Vec3),
            min,
            max,
            name: None,
            normalized: false,
            sparse: Some(json::accessor::sparse::Sparse {
                count: USize64::from(nonzero.len()),
                indices: json::accessor::sparse::Indices {
                    buffer_view: idx_view,
                    byte_offset: USize64::from(0usize),
                    component_type: Valid(json::accessor::IndexComponentType(if use_u16 {
                        json::accessor::ComponentType::U16
                    } else {
                        json::accessor::ComponentType::U32
                    })),
                    extensions: None,
                    extras: None,
                },
                values: json::accessor::sparse::Values {
                    buffer_view: val_view,
                    byte_offset: USize64::from(0usize),
                    extensions: None,
                    extras: None,
                },
                extensions: None,
                extras: None,
            }),
        });
        json::Index::new(acc_idx as u32)
    }

    fn push_mat4_accessor(&mut self, mats: &[Mat4]) -> json::Index<json::Accessor> {
        let mut raw = Vec::with_capacity(mats.len() * 64);
        for m in mats {
            for c in m.to_cols_array() {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        let view = self.push_view(&raw, None);
        self.push_accessor(
            view,
            mats.len(),
            json::accessor::GenericComponentType(json::accessor::ComponentType::F32),
            json::accessor::Type::Mat4,
            None,
            None,
        )
    }

    fn push_accessor(
        &mut self,
        buffer_view: json::Index<json::buffer::View>,
        count: usize,
        component_type: json::accessor::GenericComponentType,
        ty: json::accessor::Type,
        min: Option<json::Value>,
        max: Option<json::Value>,
    ) -> json::Index<json::Accessor> {
        let idx = self.accessors.len();
        self.accessors.push(json::Accessor {
            buffer_view: Some(buffer_view),
            byte_offset: Some(USize64::from(0usize)),
            count: USize64::from(count),
            component_type: Valid(component_type),
            extensions: None,
            extras: None,
            type_: Valid(ty),
            min,
            max,
            name: None,
            normalized: false,
            sparse: None,
        });
        json::Index::new(idx as u32)
    }
}

/// Export an [`EquippedCharacter`] into a self-contained glTF 2.0 binary (`.glb`).
pub fn export_glb(equipped: &EquippedCharacter) -> Result<Vec<u8>, GltfExportError> {
    export_glb_with_extras(equipped, &ExportExtras::default())
}

fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, GltfExportError> {
    let mut buf = Cursor::new(Vec::new());
    image::write_buffer_with_format(
        &mut buf,
        &img.data,
        img.width,
        img.height,
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|e| GltfExportError::Json(format!("PNG encode failed: {e}")))?;
    Ok(buf.into_inner())
}

/// Export an [`EquippedCharacter`] with embedded procedural skin/eye/hair PNG
/// textures and extra anatomical meshes (eyes, teeth, tongue, hair cards).
#[allow(clippy::too_many_lines)]
pub fn export_glb_with_extras(
    equipped: &EquippedCharacter,
    extras: &ExportExtras<'_>,
) -> Result<Vec<u8>, GltfExportError> {
    export_glb_with_catalog(equipped, extras, &MaterialSynthCatalog::with_builtins())
}

/// Export using the same registered equipment material generators as the live character.
#[allow(clippy::too_many_lines)]
pub fn export_glb_with_catalog(
    equipped: &EquippedCharacter,
    extras: &ExportExtras<'_>,
    catalog: &MaterialSynthCatalog,
) -> Result<Vec<u8>, GltfExportError> {
    let mut bin = BinBuilder::new();
    let mut images: Vec<json::Image> = Vec::new();
    let mut textures: Vec<json::Texture> = Vec::new();
    let mut materials: Vec<json::Material> = Vec::new();
    let mut meshes: Vec<json::Mesh> = Vec::new();
    let mut nodes: Vec<json::Node> = Vec::new();
    let mut extensions_used: Vec<String> = Vec::new();

    let mut push_png_texture =
        |img: &RgbaImage, sampler| -> Result<json::Index<json::Texture>, GltfExportError> {
            let png = encode_png(img)?;
            let view = bin.push_view(&png, None);
            let img_idx = json::Index::new(images.len() as u32);
            images.push(json::Image {
                buffer_view: Some(view),
                mime_type: Some(json::image::MimeType("image/png".into())),
                name: None,
                uri: None,
                extensions: None,
                extras: None,
            });
            let tex_idx = json::Index::new(textures.len() as u32);
            textures.push(json::Texture {
                name: None,
                sampler,
                source: img_idx,
                extensions: None,
                extras: None,
            });
            Ok(tex_idx)
        };

    // Clamp-to-edge sampler for non-tiling character/portrait atlas textures.
    let mut samplers: Vec<json::texture::Sampler> = vec![json::texture::Sampler {
        wrap_s: Valid(json::texture::WrappingMode::ClampToEdge),
        wrap_t: Valid(json::texture::WrappingMode::ClampToEdge),
        ..Default::default()
    }];
    let clamp_sampler = Some(json::Index::new(0));

    let skin_tex_ids = if let Some(st) = extras.skin_textures {
        Some((
            push_png_texture(&st.albedo, clamp_sampler)?,
            push_png_texture(&st.normal, clamp_sampler)?,
            push_png_texture(&st.orm, clamp_sampler)?,
        ))
    } else {
        None
    };
    let eye_tex_id = extras
        .eye_texture
        .map(|img| push_png_texture(img, clamp_sampler))
        .transpose()?;
    let hair_tex_id = extras
        .hair_texture
        .map(|img| push_png_texture(img, clamp_sampler))
        .transpose()?;

    // Portrait cards have different alpha layouts from the scalp coverage beneath them.
    let atlas_key = |binding: &MaterialBinding| match binding.material.as_str() {
        "hair:cards"
            if binding.params.get("strand_atlas")
                == Some(&ashlar_people::MaterialParam::Bool(true)) =>
        {
            Some("hair:strand_atlas")
        }
        "hair:eyebrows" => Some("hair:eyebrows"),
        "anatomy:eyelashes" => Some("anatomy:eyelashes"),
        "hair:beard" => Some("hair:beard"),
        "hair:beard_cards" => Some("hair:beard_cards"),
        _ => None,
    };
    let mut portrait_maps: BTreeMap<&'static str, (TextureIndex, Option<TextureIndex>)> =
        BTreeMap::new();
    let appearance = &equipped.character.spec.appearance;
    for key in extras
        .extra_skinned_meshes
        .iter()
        .filter_map(|mesh| atlas_key(&mesh.material))
    {
        if let std::collections::btree_map::Entry::Vacant(entry) = portrait_maps.entry(key) {
            let (albedo, normal) = match key {
                "hair:strand_atlas" => {
                    let set = ashlar_people_skin::generate_hair_card_atlas(appearance, 1024);
                    (set.albedo, Some(set.normal))
                }
                "hair:beard_cards" => {
                    let set = ashlar_people_skin::generate_beard_card_atlas(appearance, 1024);
                    (set.albedo, Some(set.normal))
                }
                "hair:eyebrows" => (
                    ashlar_people_skin::generate_eyebrow_texture(appearance, 512),
                    None,
                ),
                "anatomy:eyelashes" => (
                    ashlar_people_skin::generate_eyelash_texture(appearance, 512),
                    None,
                ),
                _ => {
                    let set = ashlar_people_skin::generate_beard_texture(appearance, 512);
                    (set.albedo, Some(set.normal))
                }
            };
            let alb_id = push_png_texture(&albedo, clamp_sampler)?;
            let norm_id = normal
                .as_ref()
                .map(|n| push_png_texture(n, clamp_sampler))
                .transpose()?;
            entry.insert((alb_id, norm_id));
        }
    }

    let mut baked = Vec::new();
    let mut equipment_indices = Vec::new();
    for (binding, resolution) in equipped
        .skinned_equipment
        .iter()
        .map(|m| (&m.material, 512))
        .chain(
            equipped
                .rigid_attachments
                .iter()
                .map(|a| (&a.material, 256)),
        )
    {
        if let Some(index) = baked
            .iter()
            .position(|&(key, size, _, _)| key == binding && size == resolution)
        {
            equipment_indices.push(index);
            continue;
        }
        let set = catalog.synthesize(binding, resolution)?;
        let wrap_s = Valid(json::texture::WrappingMode::Repeat);
        let wrap_t = Valid(if binding.repeats_v() {
            json::texture::WrappingMode::Repeat
        } else {
            json::texture::WrappingMode::ClampToEdge
        });
        let index = samplers
            .iter()
            .position(|s| s.wrap_s == wrap_s && s.wrap_t == wrap_t)
            .unwrap_or_else(|| {
                samplers.push(json::texture::Sampler {
                    wrap_s,
                    wrap_t,
                    ..Default::default()
                });
                samplers.len() - 1
            });
        let sampler = Some(json::Index::new(index as u32));
        let maps = (
            push_png_texture(&set.albedo, sampler)?,
            push_png_texture(&set.normal, sampler)?,
            push_png_texture(&set.orm, sampler)?,
        );
        equipment_indices.push(baked.len());
        baked.push((binding, resolution, maps, Vec2::from_array(set.uv_scale)));
    }

    let mut add_material = |binding: &MaterialBinding,
                            equipment_maps: Option<PbrMaps>|
     -> json::Index<json::Material> {
        let fb = binding.fallback;
        let ior_ext = if (fb.ior - 1.5).abs() > 1e-3 {
            if !extensions_used.iter().any(|e| e == "KHR_materials_ior") {
                extensions_used.push("KHR_materials_ior".into());
            }
            Some(json::extensions::material::Ior {
                ior: json::extensions::material::IndexOfRefraction(fb.ior),
                extras: None,
            })
        } else {
            None
        };
        let mat_extensions = ior_ext.map(|ior| json::extensions::material::Material {
            ior: Some(ior),
            ..Default::default()
        });

        let tex_info = |idx: json::Index<json::Texture>| json::texture::Info {
            index: idx,
            tex_coord: 0,
            extensions: None,
            extras: None,
        };

        let (
            base_tex,
            normal_tex,
            mr_tex,
            occ_tex,
            base_factor,
            alpha_mode,
            alpha_cutoff,
            double_sided,
        ) = if let Some((alb, norm, orm)) = equipment_maps.or_else(|| {
            (binding.material == "skin:human")
                .then_some(skin_tex_ids)
                .flatten()
        }) {
            (
                Some(tex_info(alb)),
                Some(json::material::NormalTexture {
                    index: norm,
                    scale: if equipment_maps.is_some() { 1.0 } else { 0.7 },
                    tex_coord: 0,
                    extensions: None,
                    extras: None,
                }),
                Some(tex_info(orm)),
                Some(json::material::OcclusionTexture {
                    index: orm,
                    strength: json::material::StrengthFactor(if equipment_maps.is_some() {
                        1.0
                    } else {
                        0.65
                    }),
                    tex_coord: 0,
                    extensions: None,
                    extras: None,
                }),
                [1.0, 1.0, 1.0, 1.0],
                json::material::AlphaMode::Opaque,
                None,
                false,
            )
        } else if binding.material == "anatomy:eye"
            && let Some(et) = eye_tex_id
        {
            (
                Some(tex_info(et)),
                None,
                None,
                None,
                [1.0, 1.0, 1.0, 1.0],
                json::material::AlphaMode::Opaque,
                None,
                false,
            )
        } else if let Some(&(tex, norm)) = atlas_key(binding).and_then(|key| portrait_maps.get(key))
        {
            (
                Some(tex_info(tex)),
                norm.map(|n| json::material::NormalTexture {
                    index: n,
                    scale: 1.0,
                    tex_coord: 0,
                    extensions: None,
                    extras: None,
                }),
                None,
                None,
                [1.; 4],
                json::material::AlphaMode::Mask,
                Some(json::material::AlphaCutoff(0.22)),
                true,
            )
        } else if binding.material == "anatomy:tear_meniscus" {
            (
                None,
                None,
                None,
                None,
                fb.base_color,
                json::material::AlphaMode::Blend,
                None,
                true,
            )
        } else if binding.material == "hair:cards"
            && let Some(ht) = hair_tex_id
        {
            (
                Some(tex_info(ht)),
                None,
                None,
                None,
                [1.0, 1.0, 1.0, 1.0],
                json::material::AlphaMode::Mask,
                Some(json::material::AlphaCutoff(0.32)),
                true,
            )
        } else {
            (
                None,
                None,
                None,
                None,
                fb.base_color,
                json::material::AlphaMode::Opaque,
                None,
                false,
            )
        };

        let idx = materials.len();
        materials.push(json::Material {
            alpha_cutoff,
            alpha_mode: Valid(alpha_mode),
            double_sided: double_sided || binding.is_double_sided(),
            name: Some(binding.material.clone()),
            pbr_metallic_roughness: json::material::PbrMetallicRoughness {
                base_color_factor: json::material::PbrBaseColorFactor(base_factor),
                base_color_texture: base_tex,
                metallic_factor: json::material::StrengthFactor(if mr_tex.is_some() {
                    1.0
                } else {
                    fb.metallic
                }),
                roughness_factor: json::material::StrengthFactor(if mr_tex.is_some() {
                    1.0
                } else {
                    fb.roughness
                }),
                metallic_roughness_texture: mr_tex,
                extensions: None,
                extras: None,
            },
            normal_texture: normal_tex,
            occlusion_texture: occ_tex,
            emissive_texture: None,
            emissive_factor: json::material::EmissiveFactor([0.0, 0.0, 0.0]),
            extensions: mat_extensions,
            extras: None,
        });
        json::Index::new(idx as u32)
    };

    // 1. Skeleton joint nodes (node indices `0..bone_count`).
    let bones = &equipped.character.skeleton.bones;
    let mut bone_children: Vec<Vec<json::Index<json::Node>>> = vec![Vec::new(); bones.len()];
    let mut root_bone_nodes: Vec<json::Index<json::Node>> = Vec::new();

    for (i, bone) in bones.iter().enumerate() {
        let node_idx = json::Index::new(i as u32);
        if let Some(parent) = bone.parent
            && let Some(slot) = bone_children.get_mut(parent as usize)
        {
            slot.push(node_idx);
        } else {
            root_bone_nodes.push(node_idx);
        }
        nodes.push(json::Node {
            name: Some(bone.name.clone()),
            translation: Some(bone.local_translation.to_array()),
            rotation: Some(json::scene::UnitQuaternion(bone.local_rotation.to_array())),
            ..Default::default()
        });
    }

    // 2. Skin asset (inverse bind matrices + joint node list, guarded for empty skeletons).
    let (skins, skin_idx) = if bones.is_empty() {
        (Vec::new(), None)
    } else {
        let ibm_accessor =
            bin.push_mat4_accessor(&equipped.character.skeleton.inverse_bind_matrices());
        let joint_indices: Vec<json::Index<json::Node>> = (0..bones.len())
            .map(|i| json::Index::new(i as u32))
            .collect();
        (
            vec![json::Skin {
                extensions: None,
                extras: None,
                inverse_bind_matrices: Some(ibm_accessor),
                joints: joint_indices,
                name: Some("skeleton".into()),
                skeleton: root_bone_nodes.first().copied(),
            }],
            Some(json::Index::new(0)),
        )
    };

    // 2b. Export every solved socket (standard and custom) as an empty node under its parent bone.
    for socket in equipped.character.sockets.all() {
        let node_idx = json::Index::new(nodes.len() as u32);
        nodes.push(json::Node {
            name: Some(socket.name.clone()),
            translation: Some(socket.local_translation.to_array()),
            rotation: Some(json::scene::UnitQuaternion(
                socket.local_rotation.to_array(),
            )),
            ..Default::default()
        });
        if let Some(children) = bone_children.get_mut(socket.parent_bone as usize) {
            children.push(node_idx);
        }
    }

    // Helper: add a skinned BakedMesh + mesh node.
    let mut scene_roots: Vec<json::Index<json::Node>> = Vec::new();
    scene_roots.extend(root_bone_nodes.iter().copied());

    let gear_materials: Vec<_> = baked
        .iter()
        .map(|&(binding, _, maps, scale)| (add_material(binding, Some(maps)), scale))
        .collect();
    let (gear_indices, attachment_indices) =
        equipment_indices.split_at(equipped.skinned_equipment.len());

    let mut add_skinned_mesh = |mesh: &BakedMesh, gear: Option<usize>| {
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            return;
        }
        let (mat_idx, scale) = gear.map_or_else(
            || (add_material(&mesh.material, None), Vec2::ONE),
            |index| gear_materials[index],
        );
        let pos_acc = bin.push_vec3_accessor(
            &mesh.positions,
            Some(json::buffer::Target::ArrayBuffer),
            true,
        );
        let norm_acc = bin.push_vec3_accessor(
            &mesh.normals,
            Some(json::buffer::Target::ArrayBuffer),
            false,
        );
        let tan_acc =
            bin.push_vec4_accessor(&mesh.tangents, Some(json::buffer::Target::ArrayBuffer));
        let uv_acc =
            bin.push_vec2_accessor(&mesh.uvs, scale, Some(json::buffer::Target::ArrayBuffer));
        let joint_idx_acc =
            bin.push_u16x4_accessor(&mesh.joint_indices, Some(json::buffer::Target::ArrayBuffer));
        let joint_wt_acc =
            bin.push_f32x4_accessor(&mesh.joint_weights, Some(json::buffer::Target::ArrayBuffer));
        let idx_acc = bin.push_indices(&mesh.indices, mesh.positions.len());

        let mut attributes = BTreeMap::new();
        attributes.insert(Valid(json::mesh::Semantic::Positions), pos_acc);
        attributes.insert(Valid(json::mesh::Semantic::Normals), norm_acc);
        attributes.insert(Valid(json::mesh::Semantic::Tangents), tan_acc);
        attributes.insert(Valid(json::mesh::Semantic::TexCoords(0)), uv_acc);
        attributes.insert(Valid(json::mesh::Semantic::Joints(0)), joint_idx_acc);
        attributes.insert(Valid(json::mesh::Semantic::Weights(0)), joint_wt_acc);

        let mut targets = Vec::with_capacity(mesh.morph_targets.len());
        let mut target_names = Vec::with_capacity(mesh.morph_targets.len());
        for mt in &mesh.morph_targets {
            let dp = bin.push_sparse_vec3_accessor(&mt.position_deltas, true);
            let dn = bin.push_sparse_vec3_accessor(&mt.normal_deltas, false);
            targets.push(json::mesh::MorphTarget {
                positions: Some(dp),
                normals: Some(dn),
                tangents: None,
            });
            target_names.push(mt.name.clone());
        }

        let weights = if targets.is_empty() {
            None
        } else {
            Some(vec![0.0; targets.len()])
        };
        let mesh_extras = if target_names.is_empty() {
            None
        } else {
            let val = serde_json::json!({ "targetNames": target_names }).to_string();
            json::extras::RawValue::from_string(val).ok()
        };

        let mesh_idx = json::Index::new(meshes.len() as u32);
        meshes.push(json::Mesh {
            extensions: None,
            extras: mesh_extras,
            name: Some(mesh.name.clone()),
            primitives: vec![json::mesh::Primitive {
                attributes,
                extensions: None,
                extras: None,
                indices: Some(idx_acc),
                material: Some(mat_idx),
                mode: Valid(json::mesh::Mode::Triangles),
                targets: if targets.is_empty() {
                    None
                } else {
                    Some(targets)
                },
            }],
            weights,
        });

        let node_idx = json::Index::new(nodes.len() as u32);
        nodes.push(json::Node {
            name: Some(mesh.name.clone()),
            mesh: Some(mesh_idx),
            skin: skin_idx,
            ..Default::default()
        });
        scene_roots.push(node_idx);
    };

    // Export body + auxiliary anatomical meshes (teeth, tongue) + eyes/hair + skinned equipment.
    add_skinned_mesh(&equipped.character.body_mesh, None);
    for aux in &equipped.character.aux_meshes {
        add_skinned_mesh(aux, None);
    }
    for extra in extras.extra_skinned_meshes {
        add_skinned_mesh(extra, None);
    }
    for (eq, &index) in equipped.skinned_equipment.iter().zip(gear_indices) {
        add_skinned_mesh(eq, Some(index));
    }

    // 3. Export rigid socket attachments parented directly under their bone nodes.
    let mut add_rigid_attachment = |att: &FittedAttachment, index: usize| {
        if att.positions.is_empty() || att.indices.is_empty() {
            return;
        }
        let (mat_idx, scale) = gear_materials[index];
        let pos_acc = bin.push_vec3_accessor(
            &att.positions,
            Some(json::buffer::Target::ArrayBuffer),
            true,
        );
        let norm_acc =
            bin.push_vec3_accessor(&att.normals, Some(json::buffer::Target::ArrayBuffer), false);
        let tan_acc =
            bin.push_vec4_accessor(&att.tangents, Some(json::buffer::Target::ArrayBuffer));
        let uv_acc =
            bin.push_vec2_accessor(&att.uvs, scale, Some(json::buffer::Target::ArrayBuffer));
        let idx_acc = bin.push_indices(&att.indices, att.positions.len());

        let mut attributes = BTreeMap::new();
        attributes.insert(Valid(json::mesh::Semantic::Positions), pos_acc);
        attributes.insert(Valid(json::mesh::Semantic::Normals), norm_acc);
        attributes.insert(Valid(json::mesh::Semantic::Tangents), tan_acc);
        attributes.insert(Valid(json::mesh::Semantic::TexCoords(0)), uv_acc);

        let mesh_idx = json::Index::new(meshes.len() as u32);
        meshes.push(json::Mesh {
            extensions: None,
            extras: None,
            name: Some(att.name.clone()),
            primitives: vec![json::mesh::Primitive {
                attributes,
                extensions: None,
                extras: None,
                indices: Some(idx_acc),
                material: Some(mat_idx),
                mode: Valid(json::mesh::Mode::Triangles),
                targets: None,
            }],
            weights: None,
        });

        let node_idx = json::Index::new(nodes.len() as u32);
        nodes.push(json::Node {
            name: Some(att.name.clone()),
            mesh: Some(mesh_idx),
            translation: Some(att.bone_local_translation.to_array()),
            rotation: Some(json::scene::UnitQuaternion(
                att.bone_local_rotation.to_array(),
            )),
            ..Default::default()
        });
        if let Some(children) = bone_children.get_mut(att.parent_bone as usize) {
            children.push(node_idx);
        } else {
            scene_roots.push(node_idx);
        }
    };

    for (att, &index) in equipped.rigid_attachments.iter().zip(attachment_indices) {
        add_rigid_attachment(att, index);
    }

    // Wire finalized bone children back into bone nodes.
    for (bone_idx, children) in bone_children.into_iter().enumerate() {
        if !children.is_empty() {
            nodes[bone_idx].children = Some(children);
        }
    }

    bin.align4();

    let root = json::Root {
        asset: json::Asset {
            generator: Some("ashlar's people 0.1.0".into()),
            version: "2.0".into(),
            ..Default::default()
        },
        buffers: vec![json::Buffer {
            byte_length: USize64::from(bin.bytes.len()),
            extensions: None,
            extras: None,
            name: None,
            uri: None,
        }],
        buffer_views: bin.views,
        accessors: bin.accessors,
        images,
        textures,
        samplers,
        materials,
        meshes,
        nodes,
        skins,
        scenes: vec![json::Scene {
            extensions: None,
            extras: None,
            name: Some("Character".into()),
            nodes: scene_roots,
        }],
        scene: Some(json::Index::new(0)),
        extensions_used,
        ..Default::default()
    };

    let mut json_bytes =
        json::serialize::to_vec(&root).map_err(|e| GltfExportError::Json(e.to_string()))?;
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.bytes.len();
    let mut glb = Vec::with_capacity(total_len);
    // GLB header: magic, version (2), total length
    glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes()); // "glTF"
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    // JSON chunk
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes()); // "JSON"
    glb.extend_from_slice(&json_bytes);
    // BIN chunk
    glb.extend_from_slice(&(bin.bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes()); // "BIN\0"
    glb.extend_from_slice(&bin.bytes);

    Ok(glb)
}

#[cfg(test)]
mod tests {
    use ashlar_people::{CharacterSpec, build_synthetic_pack};
    use ashlar_people_wardrobe::{EquipmentLoadout, assemble_equipped_character, starter};

    use super::*;

    #[test]
    fn glb_round_trip_validates_skin_morphs_and_socket_attachments() {
        let pack = build_synthetic_pack();
        let spec = CharacterSpec::random(42);
        let loadout = EquipmentLoadout {
            garments: vec![
                starter::starter_tunic(&pack),
                starter::starter_trousers(&pack),
            ],
            plates: vec![
                starter::starter_cuirass(),
                starter::starter_pauldron(true),
                starter::starter_pauldron(false),
            ],
            attachments: vec![starter::starter_longsword(), starter::starter_kite_shield()],
        };
        let equipped = assemble_equipped_character(&pack, &spec, &loadout).expect("assemble");
        let glb_bytes = export_glb(&equipped).expect("export glb");

        let parsed = gltf::Gltf::from_slice(&glb_bytes).expect("parse exported glb");
        assert_eq!(parsed.skins().count(), 1);
        let skin = parsed.skins().next().expect("skin");
        assert_eq!(
            skin.joints().count(),
            equipped.character.skeleton.bones.len()
        );

        // Body + 2 garments + 3 plates + 2 rigid attachments = 8 meshes
        assert_eq!(parsed.meshes().count(), 8);

        // Verify body mesh carries all runtime ARKit expression morph targets.
        let body_mesh = parsed
            .meshes()
            .find(|m| m.name() == Some("human_body"))
            .expect("human_body mesh");
        let prim = body_mesh.primitives().next().expect("body primitive");
        assert_eq!(
            prim.morph_targets().count(),
            equipped.character.body_mesh.morph_targets.len()
        );

        // Verify sword AND exported socket empty node are parented under hand_r bone node.
        let hand_r = parsed
            .nodes()
            .find(|n| n.name() == Some("hand_r"))
            .expect("hand_r bone node");
        assert!(
            hand_r
                .children()
                .any(|c| c.name() == Some("steel_longsword")),
            "longsword must be a child of hand_r"
        );
        assert!(
            hand_r
                .children()
                .any(|c| c.name() == Some("socket_hand_grip_r")),
            "socket_hand_grip_r must be exported as an empty node under hand_r"
        );
        // Synthetic mesh has < 65,536 verts so indices narrow to U16.
        assert_eq!(
            prim.indices().expect("indices").data_type(),
            gltf::accessor::DataType::U16
        );
    }

    #[test]
    fn wardrobe_exports_shared_pbr_maps_with_the_recipe_sampler_and_sidedness() {
        use ashlar_people_wardrobe::{OutfitPreset, assemble_wardrobe};
        let equipped = assemble_wardrobe(
            &build_synthetic_pack(),
            &CharacterSpec::default(),
            &OutfitPreset::Paladin.build(),
            &EquipmentLoadout::default(),
        )
        .expect("paladin");
        let bytes = export_glb(&equipped).expect("export");
        let document = gltf::Gltf::from_slice(&bytes).expect("validated GLB");
        let material = |name| {
            document
                .meshes()
                .find(|m| m.name() == Some(name))
                .expect("mesh")
                .primitives()
                .next()
                .expect("primitive")
                .material()
        };
        let cloth = material("ranger_cloak");
        assert!(cloth.double_sided());
        let pbr = cloth.pbr_metallic_roughness();
        let albedo = pbr.base_color_texture().expect("dyed albedo").texture();
        assert_eq!(
            albedo.sampler().wrap_t(),
            gltf::texture::WrappingMode::ClampToEdge
        );
        assert!(cloth.normal_texture().is_some());
        assert_eq!(
            pbr.metallic_roughness_texture()
                .expect("ORM")
                .texture()
                .index(),
            cloth.occlusion_texture().expect("AO").texture().index()
        );
        let wool = material("wool_trousers")
            .pbr_metallic_roughness()
            .base_color_texture()
            .expect("wool")
            .texture();
        assert_eq!(wool.sampler().wrap_t(), gltf::texture::WrappingMode::Repeat);
        assert_eq!(
            material("vambrace_l").index(),
            material("vambrace_r").index()
        );
    }

    #[test]
    fn canonical_hm08_lod0_full_textured_glb_round_trip() {
        let pack_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/people/canonical.bodypack");
        let bytes = match std::fs::read(&pack_path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
            Err(err) => panic!("reading {}: {err}", pack_path.display()),
        };
        let pack = ashlar_people::decode_body_pack(&bytes).expect("decode canonical.bodypack");
        let mut spec = CharacterSpec::random(7);
        spec.lod = ashlar_people::LodLevel::Lod0Hero;
        let loadout = EquipmentLoadout {
            garments: vec![
                starter::starter_tunic(&pack),
                starter::starter_trousers(&pack),
            ],
            plates: vec![starter::starter_cuirass()],
            attachments: vec![starter::starter_longsword(), starter::starter_kite_shield()],
        };
        let equipped = assemble_equipped_character(&pack, &spec, &loadout).expect("assemble");
        assert!(equipped.character.eyes.is_some());
        assert_eq!(equipped.character.aux_meshes.len(), 2);

        let skin_tex = ashlar_people_skin::generate_skin_textures(
            &pack.mesh,
            &spec.appearance,
            equipped.character.eyes,
            spec.seed,
            512,
        );
        let eye_tex = ashlar_people_skin::generate_eye_texture(&spec.appearance, 256);
        let hair_set = ashlar_people_skin::generate_hair_textures(&spec.appearance, 256);
        let hair_tex = hair_set.albedo;
        let extra_meshes = ashlar_people_skin::PortraitMeshes::build(
            &equipped.character,
            &pack.mesh,
            ashlar_people_skin::HairStyle::ShortCrop,
            equipped.hair_clip_mode,
        )
        .into_meshes();
        let extras = ExportExtras {
            skin_textures: Some(&skin_tex),
            eye_texture: Some(&eye_tex),
            hair_texture: Some(&hair_tex),
            extra_skinned_meshes: &extra_meshes,
        };
        let glb = export_glb_with_extras(&equipped, &extras).expect("export canonical glb");
        let parsed = gltf::Gltf::from_slice(&glb).expect("parse canonical glb");
        assert_eq!(parsed.skins().next().expect("skin").joints().count(), 53);
        // Skin (3), eye (1) and base hair (1), five PBR equipment bindings (3*5),
        // then lashes (1), brows (1), hair card atlas (albedo+normal = 2), and
        // any distinct beard card/mesh layers (albedo+normal = 2 each).
        let beard_keys: std::collections::BTreeSet<&str> = extra_meshes
            .iter()
            .filter_map(|m| match m.material.material.as_str() {
                "hair:beard" => Some("hair:beard"),
                "hair:beard_cards" => Some("hair:beard_cards"),
                _ => None,
            })
            .collect();
        assert_eq!(
            parsed.images().count(),
            5 + 3 * 5 + 4 + 2 * beard_keys.len()
        );
        for name in ["anatomy:eyelashes", "hair:eyebrows"] {
            let material = parsed
                .materials()
                .find(|m| m.name() == Some(name))
                .expect("portrait material");
            assert_eq!(material.alpha_mode(), gltf::material::AlphaMode::Mask);
            assert!(material.double_sided());
            assert!(
                material
                    .pbr_metallic_roughness()
                    .base_color_texture()
                    .is_some()
            );
        }
        let body = parsed
            .meshes()
            .find(|m| m.name() == Some("human_body"))
            .expect("human_body");
        let prim = body.primitives().next().expect("prim");
        assert!(prim.morph_targets().count() >= 20);
        // Morph targets on canonical LOD0 should use glTF sparse accessors for compact files.
        let sparse_targets = prim
            .morph_targets()
            .filter(|t| t.positions().and_then(|a| a.sparse()).is_some())
            .count();
        assert!(
            sparse_targets > 0,
            "morph targets should use sparse accessors"
        );
    }
}
