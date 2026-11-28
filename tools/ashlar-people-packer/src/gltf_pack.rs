//! Open-schema Blender / glTF 2.0 (`.glb`/`.gltf`) → `.bodypack` v3 compiler.
//!
//! Compiles any rigged glTF 2.0 character (realistic human, stylized hero,
//! fantasy species with tails/wings/horns, robot, quadruped) together with an
//! optional `.bodypack.ron` sidecar manifest into a validated `.bodypack` v3
//! archive with:
//! - True split-seam face-varying UVs (`uv_pool` + `face_uvs`)
//! - Arbitrary non-identity bone bind rotations in topological parent order
//! - Automatic semantic [`BoneRole`] inference (Rigify, Mixamo, UE, VRM, HM08)
//! - Shape keys / morph targets packed as sparse quantized [`MorphTargetDef`]s
//! - Pack-declared regions, sockets (including `socket_*` empty nodes),
//!   landmarks, custom sliders, head-swap rules, and height policies.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

use anyhow::{Context, Result, bail};
use ashlar_people::{
    AuxMorphPolicy, AuxSubmeshTemplate, BodyPack, BodyRegion, BoneRole, BoneTemplate,
    CanonicalMesh, ColliderTemplate, FrameRule, HeadSwapSpec, HeightPolicy, LandmarkRule,
    MorphCategory, MorphTargetDef, PbrFallback, RegionDef, SliderDef, SocketTemplate,
    ensure_hero_rig, infer_bone_role, normalize_weights, populate_standard_landmarks,
};
use glam::{Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Optional `.bodypack.ron` sidecar manifest controlling how a glTF/Blender
/// character is compiled into a `.bodypack` v3 archive.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GltfPackManifest {
    /// Human-readable pack identifier.
    pub name: Option<String>,
    /// SPDX license identifier.
    pub license: Option<String>,
    /// Explicit primary mesh or node name (defaults to the largest skinned mesh).
    pub primary_mesh: Option<String>,
    /// Explicit bone-name → semantic [`BoneRole`] overrides.
    pub bone_roles: BTreeMap<String, BoneRole>,
    /// Pack-declared region definitions (if empty, derived from material names or humanoid defaults).
    pub regions: Vec<RegionDef>,
    /// Map glTF material or primitive name → region name in [`Self::regions`].
    pub material_regions: BTreeMap<String, String>,
    /// Pack-declared named sockets (in addition to any `socket_*` empty nodes in the glTF).
    pub sockets: Vec<GltfSocketSpec>,
    /// Pack-declared named landmarks (in addition to bone-derived landmarks).
    pub landmarks: BTreeMap<String, GltfLandmarkSpec>,
    /// Pack-declared custom sliders mapping named controls onto glTF shape keys.
    pub sliders: Vec<SliderDef>,
    /// Shape-key names treated as runtime [`MorphCategory::Expression`] targets
    /// (in addition to standard `ARKit` names which are auto-classified).
    pub expression_morphs: Vec<String>,
    /// Optional head-swap seam specification for shared-body composition.
    pub head_swap: Option<GltfHeadSwapSpec>,
    /// Height normalization & grounding policy.
    pub height_policy: HeightPolicy,
    /// When `true`, synthesizes missing `HeroRig` twist, jaw, and eye bones.
    pub hero_rig: bool,
}

/// Socket declaration in a `.bodypack.ron` manifest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GltfSocketSpec {
    /// Socket name (e.g. `"socket_hand_grip_r"`, `"socket_tail_tip"`).
    pub name: String,
    /// Parent bone name in the glTF skeleton.
    pub parent_bone: String,
    /// Offset from parent bone head in character bind space (metres).
    #[serde(default)]
    pub offset: [f32; 3],
    /// Forward (+Z) direction in character bind space.
    #[serde(default = "default_forward")]
    pub forward: [f32; 3],
    /// Up (+Y) hint in character bind space.
    #[serde(default = "default_up")]
    pub up: [f32; 3],
}

fn default_forward() -> [f32; 3] {
    [0.0, 0.0, 1.0]
}

fn default_up() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}

/// Landmark declaration in a `.bodypack.ron` manifest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GltfLandmarkSpec {
    /// Anchor bone name (uses nearest mesh vertex to bone head + offset).
    pub bone: String,
    /// Offset in character bind space (metres).
    #[serde(default)]
    pub offset: [f32; 3],
}

/// Head-swap specification by region and bone names in `.bodypack.ron`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GltfHeadSwapSpec {
    /// Names of pack regions belonging to the swappable head/neck.
    pub head_regions: Vec<String>,
    /// Optional head bone name.
    pub head_bone: Option<String>,
    /// Distance past first neck ring held 100% to body shape (metres).
    #[serde(default = "default_held_m")]
    pub held_m: f32,
    /// Distance where shape becomes 100% head shape (metres).
    #[serde(default = "default_free_m")]
    pub free_m: f32,
}

fn default_held_m() -> f32 {
    0.015
}

fn default_free_m() -> f32 {
    0.07
}

/// Compile a `.glb` / `.gltf` file on disk (plus optional `.bodypack.ron`
/// manifest) into a validated `.bodypack` v3 [`BodyPack`].
pub fn compile_gltf_pack(
    gltf_path: &Path,
    manifest_path: Option<&Path>,
    force_hero_rig: bool,
) -> Result<BodyPack> {
    let manifest = if let Some(path) = manifest_path {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading manifest {}", path.display()))?;
        let m: GltfPackManifest = ron::from_str(&text)
            .with_context(|| format!("parsing manifest RON {}", path.display()))?;
        Some(m)
    } else {
        None
    };
    let bytes = std::fs::read(gltf_path)
        .with_context(|| format!("reading glTF {}", gltf_path.display()))?;
    let parsed = gltf::Gltf::from_slice(&bytes)
        .with_context(|| format!("parsing glTF {}", gltf_path.display()))?;
    let base_dir = gltf_path.parent();
    let buffers = load_gltf_buffers(&parsed, base_dir)?;
    compile_gltf_document(
        &parsed.document,
        &buffers,
        manifest.as_ref(),
        force_hero_rig,
    )
}

/// Compile an in-memory `.glb` byte slice (plus optional manifest) into a
/// validated `.bodypack` v3 [`BodyPack`].
pub fn compile_gltf_slice(
    glb_bytes: &[u8],
    manifest: Option<&GltfPackManifest>,
    force_hero_rig: bool,
) -> Result<BodyPack> {
    let parsed = gltf::Gltf::from_slice(glb_bytes).context("parsing glTF slice")?;
    let buffers = load_gltf_buffers(&parsed, None)?;
    compile_gltf_document(&parsed.document, &buffers, manifest, force_hero_rig)
}

fn load_gltf_buffers(parsed: &gltf::Gltf, base_dir: Option<&Path>) -> Result<Vec<Vec<u8>>> {
    let mut buffers = Vec::new();
    for buffer in parsed.buffers() {
        match buffer.source() {
            gltf::buffer::Source::Bin => {
                let blob = parsed
                    .blob
                    .as_ref()
                    .context("glTF buffer references BIN chunk, but none is present")?;
                buffers.push(blob.clone());
            }
            gltf::buffer::Source::Uri(uri) => {
                if let Some(rest) = uri.strip_prefix("data:") {
                    let (_, b64) = rest
                        .split_once(";base64,")
                        .context("only base64 data URIs are supported for embedded glTF buffers")?;
                    buffers.push(decode_base64(b64)?);
                } else {
                    let dir = base_dir.context(
                        "external glTF buffer URI cannot be resolved from an in-memory slice",
                    )?;
                    let path = dir.join(uri);
                    let data = std::fs::read(&path).with_context(|| {
                        format!("reading external glTF buffer {}", path.display())
                    })?;
                    buffers.push(data);
                }
            }
        }
    }
    Ok(buffers)
}

fn decode_base64(input: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        if b.is_ascii_whitespace() || b == b'=' {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => u32::from(b - b'A'),
            b'a'..=b'z' => u32::from(b - b'a') + 26,
            b'0'..=b'9' => u32::from(b - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => bail!("invalid base64 byte {b:#x} in glTF data URI"),
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_lines)]
fn compile_gltf_document(
    doc: &gltf::Document,
    buffers: &[Vec<u8>],
    manifest: Option<&GltfPackManifest>,
    force_hero_rig: bool,
) -> Result<BodyPack> {
    let default_manifest = GltfPackManifest::default();
    let cfg = manifest.unwrap_or(&default_manifest);

    // 1. Compute world transforms & parent links for every glTF node.
    let node_count = doc.nodes().len();
    let mut node_parent: Vec<Option<usize>> = vec![None; node_count];
    for node in doc.nodes() {
        for child in node.children() {
            node_parent[child.index()] = Some(node.index());
        }
    }
    let mut node_world: Vec<Mat4> = vec![Mat4::IDENTITY; node_count];
    let mut computed = vec![false; node_count];
    for i in 0..node_count {
        compute_node_world(doc, &node_parent, i, &mut node_world, &mut computed);
    }

    // 2. Select primary mesh node (prefer manifest.primary_mesh, else largest skinned mesh).
    let mut mesh_nodes: Vec<gltf::Node<'_>> = doc.nodes().filter(|n| n.mesh().is_some()).collect();
    if mesh_nodes.is_empty() {
        bail!("glTF contains no mesh nodes");
    }
    let primary_pos = if let Some(target_name) = &cfg.primary_mesh {
        mesh_nodes
            .iter()
            .position(|n| {
                n.name() == Some(target_name.as_str())
                    || n.mesh().and_then(|m| m.name()) == Some(target_name.as_str())
            })
            .with_context(|| format!("primary_mesh '{target_name}' not found in glTF"))?
    } else {
        mesh_nodes
            .iter()
            .enumerate()
            .max_by_key(|(_, n)| {
                let skinned_bonus = usize::from(n.skin().is_some()) * 10_000_000;
                let verts: usize = n.mesh().map_or(0, |m| {
                    m.primitives()
                        .filter_map(|p| p.get(&gltf::Semantic::Positions).map(|a| a.count()))
                        .sum()
                });
                skinned_bonus + verts
            })
            .map_or(0, |(idx, _)| idx)
    };
    let primary_node = mesh_nodes.remove(primary_pos);
    let primary_mesh = primary_node.mesh().context("primary node missing mesh")?;
    let primary_world = node_world[primary_node.index()];

    // 3. Extract skeleton in guaranteed parent-before-child topological order.
    let (raw_bones, gltf_joint_to_pack, node_to_pack_bone) = extract_skeleton(
        primary_node.skin(),
        doc,
        buffers,
        &node_parent,
        &node_world,
        cfg,
    )?;

    // 4. Extract primary mesh with welded topological positions + split-seam face_uvs.
    let mut regions: Vec<RegionDef> = if cfg.regions.is_empty() {
        RegionDef::standard_humanoid()
    } else {
        cfg.regions.clone()
    };
    let mut region_by_name: HashMap<String, u16> = regions
        .iter()
        .enumerate()
        .map(|(i, r)| (r.name.clone(), i as u16))
        .collect();

    let mut positions: Vec<Vec3> = Vec::new();
    let mut uvs: Vec<Vec2> = Vec::new();
    let mut uv_pool: Vec<Vec2> = Vec::new();
    let mut face_uvs: Vec<[u32; 4]> = Vec::new();
    let mut quads: Vec<[u32; 4]> = Vec::new();
    let mut face_regions: Vec<BodyRegion> = Vec::new();
    let mut face_region_ids: Vec<u16> = Vec::new();
    let mut joint_indices: Vec<[u16; 4]> = Vec::new();
    let mut joint_weights: Vec<[f32; 4]> = Vec::new();

    // Weld identical positions (within 0.01 mm) + primary joint to keep topology continuous
    // across UV seams while storing every distinct UV corner in `uv_pool`.
    let mut weld_map: HashMap<([i32; 3], u16), u32> = HashMap::new();
    let mut uv_dedup: HashMap<[u32; 2], u32> = HashMap::new();
    let mut push_uv = |uv: Vec2| -> u32 {
        let key = [uv.x.to_bits(), uv.y.to_bits()];
        *uv_dedup.entry(key).or_insert_with(|| {
            let id = uv_pool.len() as u32;
            uv_pool.push(uv);
            id
        })
    };

    let target_names = extract_mesh_target_names(&primary_mesh);
    let mut morph_accum: BTreeMap<String, Vec<Vec3>> = BTreeMap::new();
    let mut morph_order: Vec<String> = Vec::new();

    for (prim_idx, prim) in primary_mesh.primitives().enumerate() {
        let reader = prim.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
        let Some(pos_iter) = reader.read_positions() else {
            continue;
        };
        let raw_pos: Vec<Vec3> = pos_iter
            .map(|p| primary_world.transform_point3(Vec3::from_array(p)))
            .collect();
        let raw_uv: Vec<Vec2> = reader.read_tex_coords(0).map_or_else(
            || vec![Vec2::ZERO; raw_pos.len()],
            |tc| tc.into_f32().map(Vec2::from_array).collect(),
        );
        let raw_joints: Vec<[u16; 4]> = reader.read_joints(0).map_or_else(
            || vec![[0; 4]; raw_pos.len()],
            |j| {
                j.into_u16()
                    .map(|arr| {
                        arr.map(|g| gltf_joint_to_pack.get(usize::from(g)).copied().unwrap_or(0))
                    })
                    .collect()
            },
        );
        let raw_weights: Vec<[f32; 4]> = reader.read_weights(0).map_or_else(
            || vec![[1.0, 0.0, 0.0, 0.0]; raw_pos.len()],
            |w| w.into_f32().map(normalize_weights).collect(),
        );
        let raw_idx: Vec<u32> = reader.read_indices().map_or_else(
            || (0..raw_pos.len() as u32).collect(),
            |idx| idx.into_u32().collect(),
        );

        let mut local_to_topo = Vec::with_capacity(raw_pos.len());
        let mut local_to_uv = Vec::with_capacity(raw_pos.len());
        for i in 0..raw_pos.len() {
            let p = raw_pos[i];
            let uv = raw_uv.get(i).copied().unwrap_or(Vec2::ZERO);
            let ji = raw_joints[i];
            let jw = raw_weights[i];
            let quant = [
                (p.x * 100_000.0).round() as i32,
                (p.y * 100_000.0).round() as i32,
                (p.z * 100_000.0).round() as i32,
            ];
            let topo = *weld_map.entry((quant, ji[0])).or_insert_with(|| {
                let id = positions.len() as u32;
                positions.push(p);
                uvs.push(uv);
                joint_indices.push(ji);
                joint_weights.push(jw);
                id
            });
            local_to_topo.push(topo);
            local_to_uv.push(push_uv(uv));
        }

        // Determine region for this primitive from material name or manifest.
        let mat_name = prim
            .material()
            .name()
            .map_or_else(|| format!("part_{prim_idx}"), str::to_owned);
        let region_name = cfg
            .material_regions
            .get(&mat_name)
            .cloned()
            .unwrap_or_else(|| mat_name.clone());
        let region_id = if let Some(&id) = region_by_name.get(&region_name) {
            id
        } else if cfg.regions.is_empty() && BodyRegion::from_name(&region_name).is_none() {
            let id = regions.len() as u16;
            regions.push(RegionDef {
                name: region_name.clone(),
                legacy: BodyRegion::from_name(&region_name),
            });
            region_by_name.insert(region_name.clone(), id);
            id
        } else {
            region_by_name.get("chest").copied().unwrap_or(0)
        };
        let legacy_region = regions
            .get(usize::from(region_id))
            .and_then(|r| r.legacy)
            .unwrap_or(BodyRegion::Chest);

        for tri in raw_idx.as_chunks::<3>().0 {
            let a = local_to_topo[tri[0] as usize];
            let b = local_to_topo[tri[1] as usize];
            let c = local_to_topo[tri[2] as usize];
            let ua = local_to_uv[tri[0] as usize];
            let ub = local_to_uv[tri[1] as usize];
            let uc = local_to_uv[tri[2] as usize];
            quads.push([a, b, c, c]);
            face_uvs.push([ua, ub, uc, uc]);
            face_regions.push(legacy_region);
            face_region_ids.push(region_id);
        }

        // Read glTF morph targets (shape keys).
        for (ti, (disp_opt, _, _)) in reader.read_morph_targets().enumerate() {
            let Some(disp_iter) = disp_opt else {
                continue;
            };
            let t_name = target_names
                .get(ti)
                .cloned()
                .unwrap_or_else(|| format!("morph_{ti}"));
            if !morph_accum.contains_key(&t_name) {
                morph_order.push(t_name.clone());
            }
            let dense = morph_accum
                .entry(t_name)
                .or_insert_with(|| vec![Vec3::ZERO; positions.len()]);
            if dense.len() < positions.len() {
                dense.resize(positions.len(), Vec3::ZERO);
            }
            for (local_vi, d) in disp_iter.enumerate() {
                let d_world = primary_world.transform_vector3(Vec3::from_array(d));
                let topo = local_to_topo[local_vi] as usize;
                if d_world.length_squared() > dense[topo].length_squared() {
                    dense[topo] = d_world;
                }
            }
        }
    }

    if positions.is_empty() || quads.is_empty() {
        bail!("primary glTF mesh had no triangles");
    }

    // 5. Extract secondary mesh nodes as auxiliary submeshes sharing `positions` & `uv_pool`.
    let mut aux_submeshes = Vec::new();
    for aux_node in mesh_nodes {
        let Some(aux_mesh) = aux_node.mesh() else {
            continue;
        };
        let aux_world = node_world[aux_node.index()];
        let aux_name = aux_node
            .name()
            .or_else(|| aux_mesh.name())
            .unwrap_or("aux")
            .to_owned();
        let aux_parent_bone =
            node_parent[aux_node.index()].and_then(|p| node_to_pack_bone.get(&p).copied());
        for (pi, prim) in aux_mesh.primitives().enumerate() {
            let reader = prim.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
            let Some(pos_iter) = reader.read_positions() else {
                continue;
            };
            let raw_pos: Vec<Vec3> = pos_iter
                .map(|p| aux_world.transform_point3(Vec3::from_array(p)))
                .collect();
            let raw_uv: Vec<Vec2> = reader.read_tex_coords(0).map_or_else(
                || vec![Vec2::ZERO; raw_pos.len()],
                |tc| tc.into_f32().map(Vec2::from_array).collect(),
            );
            let raw_joints: Vec<[u16; 4]> = reader.read_joints(0).map_or_else(
                || vec![[aux_parent_bone.unwrap_or(0), 0, 0, 0]; raw_pos.len()],
                |j| {
                    j.into_u16()
                        .map(|arr| {
                            arr.map(|g| {
                                gltf_joint_to_pack.get(usize::from(g)).copied().unwrap_or(0)
                            })
                        })
                        .collect()
                },
            );
            let raw_weights: Vec<[f32; 4]> = reader.read_weights(0).map_or_else(
                || vec![[1.0, 0.0, 0.0, 0.0]; raw_pos.len()],
                |w| w.into_f32().map(normalize_weights).collect(),
            );
            let raw_idx: Vec<u32> = reader.read_indices().map_or_else(
                || (0..raw_pos.len() as u32).collect(),
                |idx| idx.into_u32().collect(),
            );

            let base_v = positions.len() as u32;
            let mut local_uv_ids = Vec::with_capacity(raw_pos.len());
            for i in 0..raw_pos.len() {
                positions.push(raw_pos[i]);
                let uv = raw_uv.get(i).copied().unwrap_or(Vec2::ZERO);
                uvs.push(uv);
                local_uv_ids.push(push_uv(uv));
                joint_indices.push(raw_joints[i]);
                joint_weights.push(raw_weights[i]);
            }
            let mut aux_quads = Vec::with_capacity(raw_idx.len() / 3);
            let mut aux_fuvs = Vec::with_capacity(raw_idx.len() / 3);
            for tri in raw_idx.as_chunks::<3>().0 {
                aux_quads.push([
                    base_v + tri[0],
                    base_v + tri[1],
                    base_v + tri[2],
                    base_v + tri[2],
                ]);
                aux_fuvs.push([
                    local_uv_ids[tri[0] as usize],
                    local_uv_ids[tri[1] as usize],
                    local_uv_ids[tri[2] as usize],
                    local_uv_ids[tri[2] as usize],
                ]);
            }
            let pbr = prim.material().pbr_metallic_roughness();
            let fallback = PbrFallback {
                base_color: pbr.base_color_factor(),
                metallic: pbr.metallic_factor(),
                roughness: pbr.roughness_factor(),
                ior: 1.45,
                clearcoat: 0.0,
                clearcoat_roughness: 0.2,
            };
            let part_name = if pi == 0 {
                aux_name.clone()
            } else {
                format!("{aux_name}_{pi}")
            };
            let material_key = prim
                .material()
                .name()
                .map_or_else(|| format!("custom:{part_name}"), str::to_owned);
            aux_submeshes.push(AuxSubmeshTemplate {
                name: part_name,
                material_key,
                quads: aux_quads,
                face_uvs: aux_fuvs,
                default_bone: aux_parent_bone,
                recess_z: 0.0,
                fallback,
                morph_policy: AuxMorphPolicy::PackMatched,
            });
        }
    }

    // 6. Anchor bone head/tail rules onto nearest mesh vertices + exact residual offset
    //    so rest positions stay exact while tracking morph deformations.
    let bones: Vec<BoneTemplate> = raw_bones
        .into_iter()
        .map(|rb| {
            let head = anchor_point(&positions, rb.world_head);
            let tail = anchor_point(&positions, rb.world_tail);
            BoneTemplate {
                name: rb.name,
                parent: rb.parent,
                head,
                tail,
                world_bind_rotation: rb.world_rotation,
                role: rb.role,
                twist: None,
            }
        })
        .collect();
    let bone_by_name: HashMap<String, u16> = bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.clone(), i as u16))
        .collect();

    // 7. Build sparse quantized morph targets (auto-classifying ARKit / expression morphs).
    let expr_set: BTreeSet<&str> = cfg.expression_morphs.iter().map(String::as_str).collect();
    let mut morphs = Vec::with_capacity(morph_order.len());
    for name in morph_order {
        if let Some(mut dense) = morph_accum.remove(&name) {
            if dense.len() < positions.len() {
                dense.resize(positions.len(), Vec3::ZERO);
            }
            let category = if expr_set.contains(name.as_str()) || is_standard_expression(&name) {
                MorphCategory::Expression
            } else {
                MorphCategory::Identity
            };
            morphs.push(MorphTargetDef::from_dense(name, category, &dense, 1e-5));
        }
    }

    // 8. Discover `socket_*` empty child nodes in the glTF AND apply manifest sockets.
    let mut sockets = Vec::new();
    let mut seen_sockets = BTreeSet::new();
    for node in doc.nodes() {
        let Some(name) = node.name() else {
            continue;
        };
        if node.mesh().is_some() || !name.starts_with("socket_") {
            continue;
        }
        let parent_bone = node_parent[node.index()]
            .and_then(|p| node_to_pack_bone.get(&p).copied())
            .unwrap_or(0);
        let (_, rot, pos) = node_world[node.index()].to_scale_rotation_translation();
        let origin = anchor_point(&positions, pos);
        let fwd_dir = (rot * Vec3::Z).normalize_or(Vec3::Z);
        let up_dir = (rot * Vec3::Y).normalize_or(Vec3::Y);
        let mut forward_target = origin.clone();
        forward_target.offset += fwd_dir;
        seen_sockets.insert(name.to_owned());
        sockets.push(SocketTemplate::named(
            name,
            parent_bone,
            origin,
            FrameRule {
                forward_target,
                up_hint: up_dir,
            },
        ));
    }
    for spec in &cfg.sockets {
        if seen_sockets.contains(&spec.name) {
            continue;
        }
        let parent_bone = bone_by_name.get(&spec.parent_bone).copied().unwrap_or(0);
        let base_pos = bones
            .get(usize::from(parent_bone))
            .map_or(Vec3::ZERO, |b| b.head.evaluate(&positions));
        let origin = anchor_point(&positions, base_pos + Vec3::from_array(spec.offset));
        let mut forward_target = origin.clone();
        forward_target.offset += Vec3::from_array(spec.forward).normalize_or(Vec3::Z);
        sockets.push(SocketTemplate::named(
            spec.name.clone(),
            parent_bone,
            origin,
            FrameRule {
                forward_target,
                up_hint: Vec3::from_array(spec.up).normalize_or(Vec3::Y),
            },
        ));
    }

    // 9. Build automatic per-bone capsule colliders from vertex weights.
    let mut bone_verts: HashMap<u16, BTreeSet<u32>> = HashMap::new();
    for q in &quads {
        for &vi in q {
            let b = joint_indices[vi as usize][0];
            bone_verts.entry(b).or_default().insert(vi);
        }
    }
    let colliders: Vec<ColliderTemplate> = bones
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            let verts = bone_verts.get(&(i as u16))?;
            if verts.len() < 3 {
                return None;
            }
            Some(ColliderTemplate {
                name: b.name.clone(),
                bone: i as u16,
                sample_vertices: verts.iter().step_by(2).copied().collect(),
            })
        })
        .collect();

    // 10. Named landmarks & optional head-swap spec.
    let mut landmarks = BTreeMap::new();
    for (lname, lspec) in &cfg.landmarks {
        let base_pos = bone_by_name
            .get(&lspec.bone)
            .and_then(|&bi| bones.get(usize::from(bi)))
            .map_or(Vec3::ZERO, |b| b.head.evaluate(&positions));
        landmarks.insert(
            lname.clone(),
            anchor_point(&positions, base_pos + Vec3::from_array(lspec.offset)),
        );
    }
    let head_swap = cfg.head_swap.as_ref().map(|hs| HeadSwapSpec {
        head_regions: hs
            .head_regions
            .iter()
            .filter_map(|name| region_by_name.get(name).copied())
            .collect(),
        head_bone: hs
            .head_bone
            .as_deref()
            .and_then(|n| bone_by_name.get(n).copied()),
        held_m: hs.held_m,
        free_m: hs.free_m,
    });

    let mut pack = BodyPack {
        name: cfg
            .name
            .clone()
            .or_else(|| primary_mesh.name().map(str::to_owned))
            .unwrap_or_else(|| "gltf-character".into()),
        license: cfg
            .license
            .clone()
            .unwrap_or_else(|| "MIT OR Apache-2.0".into()),
        mesh: CanonicalMesh {
            positions,
            uvs,
            uv_pool,
            face_uvs,
            quads,
            face_regions,
            face_region_ids,
            joint_indices,
            joint_weights,
        },
        regions,
        morphs,
        bones,
        sockets,
        colliders,
        eyes: None,
        aux_submeshes,
        landmarks,
        sliders: cfg.sliders.clone(),
        head_swap,
        height_policy: cfg.height_policy,
    };
    populate_standard_landmarks(&mut pack);
    if cfg.hero_rig || force_hero_rig {
        ensure_hero_rig(&mut pack);
    }
    pack.validate().context("validating compiled glTF pack")?;
    Ok(pack)
}

struct RawBone {
    name: String,
    parent: Option<u16>,
    world_head: Vec3,
    world_tail: Vec3,
    world_rotation: Quat,
    role: Option<BoneRole>,
}

fn compute_node_world(
    doc: &gltf::Document,
    parents: &[Option<usize>],
    idx: usize,
    out: &mut [Mat4],
    done: &mut [bool],
) {
    if done[idx] {
        return;
    }
    let parent_m = if let Some(p) = parents[idx] {
        compute_node_world(doc, parents, p, out, done);
        out[p]
    } else {
        Mat4::IDENTITY
    };
    let Some(node) = doc.nodes().nth(idx) else {
        done[idx] = true;
        return;
    };
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    out[idx] = parent_m * local;
    done[idx] = true;
}

#[allow(clippy::too_many_lines)]
fn extract_skeleton(
    skin: Option<gltf::Skin<'_>>,
    doc: &gltf::Document,
    buffers: &[Vec<u8>],
    node_parent: &[Option<usize>],
    node_world: &[Mat4],
    cfg: &GltfPackManifest,
) -> Result<(Vec<RawBone>, Vec<u16>, HashMap<usize, u16>)> {
    let Some(skin) = skin else {
        // Unskinned mesh: synthesize a single root bone at origin.
        let bone = RawBone {
            name: "root".into(),
            parent: None,
            world_head: Vec3::ZERO,
            world_tail: Vec3::Y * 0.2,
            world_rotation: Quat::IDENTITY,
            role: Some(BoneRole::Root),
        };
        return Ok((vec![bone], vec![0], HashMap::new()));
    };

    let joints: Vec<gltf::Node<'_>> = skin.joints().collect();
    let reader = skin.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
    let ibms: Vec<Mat4> = reader
        .read_inverse_bind_matrices()
        .map(|it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect())
        .unwrap_or_default();

    let joint_node_to_gltf_idx: HashMap<usize, usize> = joints
        .iter()
        .enumerate()
        .map(|(ji, n)| (n.index(), ji))
        .collect();

    // Find parent joint index within the skin (walking up non-joint ancestors if any).
    let mut parent_gltf_joint: Vec<Option<usize>> = vec![None; joints.len()];
    for (ji, node) in joints.iter().enumerate() {
        let mut cur = node_parent[node.index()];
        while let Some(p) = cur {
            if let Some(&pji) = joint_node_to_gltf_idx.get(&p) {
                parent_gltf_joint[ji] = Some(pji);
                break;
            }
            cur = node_parent[p];
        }
    }

    // Topological sort: parent before child.
    let mut order = Vec::with_capacity(joints.len());
    let mut placed = vec![false; joints.len()];
    while order.len() < joints.len() {
        let mut progressed = false;
        for ji in 0..joints.len() {
            if placed[ji] {
                continue;
            }
            if parent_gltf_joint[ji].is_none_or(|p| placed[p]) {
                placed[ji] = true;
                order.push(ji);
                progressed = true;
            }
        }
        if !progressed {
            bail!("cycle detected in glTF skin joint hierarchy");
        }
    }

    let mut gltf_joint_to_pack = vec![0u16; joints.len()];
    let mut node_to_pack_bone = HashMap::with_capacity(joints.len());
    for (pack_idx, &gltf_ji) in order.iter().enumerate() {
        gltf_joint_to_pack[gltf_ji] = pack_idx as u16;
        node_to_pack_bone.insert(joints[gltf_ji].index(), pack_idx as u16);
    }

    // Bind world poses (prefer IBM inverse when invertible, else node world transform).
    let mut bind_pos = vec![Vec3::ZERO; joints.len()];
    let mut bind_rot = vec![Quat::IDENTITY; joints.len()];
    for (ji, node) in joints.iter().enumerate() {
        let bind_m = ibms
            .get(ji)
            .filter(|m| m.determinant().abs() > 1e-8)
            .map_or_else(|| node_world[node.index()], Mat4::inverse);
        let (_, r, t) = bind_m.to_scale_rotation_translation();
        bind_pos[ji] = t;
        bind_rot[ji] = if r.is_finite() && r.length_squared() > 1e-6 {
            r.normalize()
        } else {
            Quat::IDENTITY
        };
    }

    // Children per glTF joint (for tail estimation).
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); joints.len()];
    for (ji, p) in parent_gltf_joint.iter().enumerate() {
        if let Some(pj) = *p {
            children[pj].push(ji);
        }
    }

    let _ = doc;
    let mut raw_bones = Vec::with_capacity(joints.len());
    for &gltf_ji in &order {
        let node = &joints[gltf_ji];
        let name = node
            .name()
            .map_or_else(|| format!("bone_{gltf_ji}"), str::to_owned);
        let parent = parent_gltf_joint[gltf_ji].map(|p| gltf_joint_to_pack[p]);
        let world_head = bind_pos[gltf_ji];
        let world_rotation = bind_rot[gltf_ji];
        let world_tail = if children[gltf_ji].is_empty() {
            world_head + (world_rotation * Vec3::Y) * 0.1
        } else {
            let sum: Vec3 = children[gltf_ji].iter().map(|&c| bind_pos[c]).sum();
            sum / (children[gltf_ji].len() as f32)
        };
        let role = cfg
            .bone_roles
            .get(&name)
            .cloned()
            .or_else(|| infer_bone_role(&name));
        raw_bones.push(RawBone {
            name,
            parent,
            world_head,
            world_tail,
            world_rotation,
            role,
        });
    }

    Ok((raw_bones, gltf_joint_to_pack, node_to_pack_bone))
}

fn anchor_point(positions: &[Vec3], world: Vec3) -> LandmarkRule {
    if let Some((best_idx, _)) = positions.iter().enumerate().min_by(|(_, a), (_, b)| {
        a.distance_squared(world)
            .total_cmp(&b.distance_squared(world))
    }) {
        LandmarkRule {
            vertices: vec![best_idx as u32],
            offset: world - positions[best_idx],
        }
    } else {
        LandmarkRule {
            vertices: Vec::new(),
            offset: world,
        }
    }
}

fn extract_mesh_target_names(mesh: &gltf::Mesh<'_>) -> Vec<String> {
    let Some(raw) = mesh.extras().as_ref().map(|e| e.get()) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    val.get("targetNames")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn is_standard_expression(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "jaw",
        "mouth",
        "eyeBlink",
        "eyeWide",
        "eyeSquint",
        "eyeLook",
        "brow",
        "cheek",
        "noseSneer",
        "tongueOut",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use ashlar_people::{
        CharacterSpec, HeightPolicy, RegionDef, SliderDef, SliderRule, decode_body_pack,
        encode_body_pack, generate_character,
    };
    use glam::{Mat4, Quat, Vec2, Vec3};
    use gltf_json as json;
    use json::validation::Checked::Valid;
    use json::validation::USize64;

    use super::*;

    /// Build a self-contained binary `.glb` for a non-humanoid tailed character:
    /// - 4 bones with non-identity bind rotations (`pelvis` -> `head`, `tail_01` -> `tail_02`)
    /// - Empty socket node `socket_tail_tip` parented under `tail_02`
    /// - Split-seam UV prism with 2 morph targets (`tail_stretch` identity + `jawOpen` expression)
    #[allow(clippy::too_many_lines)]
    fn build_non_humanoid_test_glb() -> Vec<u8> {
        let mut bin = Vec::new();
        let mut views = Vec::new();
        let mut accessors = Vec::new();

        let mut push_view = |data: &[u8], target: Option<json::buffer::Target>| {
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            let offset = bin.len();
            bin.extend_from_slice(data);
            let idx = views.len() as u32;
            views.push(json::buffer::View {
                buffer: json::Index::new(0),
                byte_length: USize64::from(data.len()),
                byte_offset: Some(USize64::from(offset)),
                byte_stride: None,
                name: None,
                target: target.map(Valid),
                extensions: None,
                extras: None,
            });
            json::Index::new(idx)
        };

        let mut push_acc = |view: json::Index<json::buffer::View>,
                            count: usize,
                            ct: json::accessor::ComponentType,
                            ty: json::accessor::Type,
                            min: Option<json::Value>,
                            max: Option<json::Value>| {
            let idx = accessors.len() as u32;
            accessors.push(json::Accessor {
                buffer_view: Some(view),
                byte_offset: Some(USize64::from(0usize)),
                count: USize64::from(count),
                component_type: Valid(json::accessor::GenericComponentType(ct)),
                extensions: None,
                extras: None,
                type_: Valid(ty),
                min,
                max,
                name: None,
                normalized: false,
                sparse: None,
            });
            json::Index::new(idx)
        };

        // 8 vertices with a deliberate UV seam (vertices 4..8 duplicate positions 0..4 with U=1.0).
        let positions = [
            Vec3::new(-0.2, 0.0, 0.2),
            Vec3::new(0.2, 0.0, 0.2),
            Vec3::new(0.2, 1.0, 0.2),
            Vec3::new(-0.2, 1.0, 0.2),
            // Same X/Y on seam with distinct UVs (simulating UV seam split)
            Vec3::new(-0.2, 0.0, 0.2),
            Vec3::new(0.2, 0.0, -0.5), // tail tip
            Vec3::new(0.2, 1.0, -0.2),
            Vec3::new(-0.2, 1.0, 0.2),
        ];
        let uvs = [
            Vec2::new(0.0, 0.0),
            Vec2::new(0.5, 0.0),
            Vec2::new(0.5, 1.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.8, 0.2),
            Vec2::new(0.8, 0.9),
            Vec2::new(1.0, 1.0),
        ];
        let joints: [[u16; 4]; 8] = [
            [0, 0, 0, 0],
            [0, 0, 0, 0],
            [1, 0, 0, 0],
            [1, 0, 0, 0],
            [0, 0, 0, 0],
            [3, 0, 0, 0], // tail tip bound to tail_02 (joint 3)
            [2, 0, 0, 0],
            [1, 0, 0, 0],
        ];
        let weights: [[f32; 4]; 8] = [[1.0, 0.0, 0.0, 0.0]; 8];
        let indices: [u16; 12] = [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];

        // Shape key 0: tail_stretch (pulls vertex 5 along -Z)
        let mut morph_tail = [Vec3::ZERO; 8];
        morph_tail[5] = Vec3::new(0.0, 0.0, -0.35);
        // Shape key 1: jawOpen (drops head vertex 2/3)
        let mut morph_jaw = [Vec3::ZERO; 8];
        morph_jaw[2] = Vec3::new(0.0, -0.04, 0.0);

        let pack_v3 = |xs: &[Vec3]| -> Vec<u8> {
            xs.iter()
                .flat_map(|v| [v.x.to_le_bytes(), v.y.to_le_bytes(), v.z.to_le_bytes()].concat())
                .collect()
        };
        let pack_v2 = |xs: &[Vec2]| -> Vec<u8> {
            xs.iter()
                .flat_map(|v| [v.x.to_le_bytes(), v.y.to_le_bytes()].concat())
                .collect()
        };

        let pos_view = push_view(
            &pack_v3(&positions),
            Some(json::buffer::Target::ArrayBuffer),
        );
        let pos_acc = push_acc(
            pos_view,
            positions.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec3,
            Some(json::Value::from(vec![-0.2, 0.0, -0.5])),
            Some(json::Value::from(vec![0.2, 1.0, 0.2])),
        );
        let uv_view = push_view(&pack_v2(&uvs), Some(json::buffer::Target::ArrayBuffer));
        let uv_acc = push_acc(
            uv_view,
            uvs.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec2,
            None,
            None,
        );
        let joint_bytes: Vec<u8> = joints
            .iter()
            .flat_map(|q| q.iter().flat_map(|x| x.to_le_bytes()))
            .collect();
        let joint_view = push_view(&joint_bytes, Some(json::buffer::Target::ArrayBuffer));
        let joint_acc = push_acc(
            joint_view,
            joints.len(),
            json::accessor::ComponentType::U16,
            json::accessor::Type::Vec4,
            None,
            None,
        );
        let weight_bytes: Vec<u8> = weights
            .iter()
            .flat_map(|q| q.iter().flat_map(|x| x.to_le_bytes()))
            .collect();
        let weight_view = push_view(&weight_bytes, Some(json::buffer::Target::ArrayBuffer));
        let weight_acc = push_acc(
            weight_view,
            weights.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec4,
            None,
            None,
        );
        let idx_bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let idx_view = push_view(&idx_bytes, Some(json::buffer::Target::ElementArrayBuffer));
        let idx_acc = push_acc(
            idx_view,
            indices.len(),
            json::accessor::ComponentType::U16,
            json::accessor::Type::Scalar,
            None,
            None,
        );

        let mt0_view = push_view(
            &pack_v3(&morph_tail),
            Some(json::buffer::Target::ArrayBuffer),
        );
        let mt0_acc = push_acc(
            mt0_view,
            morph_tail.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec3,
            Some(json::Value::from(vec![0.0, 0.0, -0.35])),
            Some(json::Value::from(vec![0.0, 0.0, 0.0])),
        );
        let mt1_view = push_view(
            &pack_v3(&morph_jaw),
            Some(json::buffer::Target::ArrayBuffer),
        );
        let mt1_acc = push_acc(
            mt1_view,
            morph_jaw.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec3,
            Some(json::Value::from(vec![0.0, -0.04, 0.0])),
            Some(json::Value::from(vec![0.0, 0.0, 0.0])),
        );

        // Non-identity bind rotations!
        let r_pelvis = Quat::from_rotation_x(0.25);
        let r_head = Quat::from_rotation_y(0.15);
        let r_tail1 = Quat::from_rotation_x(-0.45);
        let r_tail2 = Quat::from_rotation_x(-0.65);
        let ibms = [
            Mat4::from_rotation_translation(r_pelvis, Vec3::new(0.0, 0.5, 0.0)).inverse(),
            Mat4::from_rotation_translation(r_head, Vec3::new(0.0, 0.9, 0.0)).inverse(),
            Mat4::from_rotation_translation(r_tail1, Vec3::new(0.0, 0.4, -0.2)).inverse(),
            Mat4::from_rotation_translation(r_tail2, Vec3::new(0.0, 0.2, -0.5)).inverse(),
        ];
        let ibm_bytes: Vec<u8> = ibms
            .iter()
            .flat_map(|m| m.to_cols_array().into_iter().flat_map(f32::to_le_bytes))
            .collect();
        let ibm_view = push_view(&ibm_bytes, None);
        let ibm_acc = push_acc(
            ibm_view,
            ibms.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Mat4,
            None,
            None,
        );

        let mut attributes = BTreeMap::new();
        attributes.insert(Valid(json::mesh::Semantic::Positions), pos_acc);
        attributes.insert(Valid(json::mesh::Semantic::TexCoords(0)), uv_acc);
        attributes.insert(Valid(json::mesh::Semantic::Joints(0)), joint_acc);
        attributes.insert(Valid(json::mesh::Semantic::Weights(0)), weight_acc);

        let mesh_extras = json::extras::RawValue::from_string(
            serde_json::json!({ "targetNames": ["tail_stretch", "jawOpen"] }).to_string(),
        )
        .ok();

        let nodes = vec![
            // 0: pelvis
            json::Node {
                name: Some("pelvis".into()),
                children: Some(vec![json::Index::new(1), json::Index::new(2)]),
                translation: Some([0.0, 0.5, 0.0]),
                rotation: Some(json::scene::UnitQuaternion(r_pelvis.to_array())),
                ..Default::default()
            },
            // 1: head
            json::Node {
                name: Some("head".into()),
                translation: Some([0.0, 0.4, 0.0]),
                rotation: Some(json::scene::UnitQuaternion(
                    (r_pelvis.inverse() * r_head).to_array(),
                )),
                ..Default::default()
            },
            // 2: tail_01
            json::Node {
                name: Some("tail_01".into()),
                children: Some(vec![json::Index::new(3)]),
                translation: Some([0.0, -0.1, -0.2]),
                rotation: Some(json::scene::UnitQuaternion(
                    (r_pelvis.inverse() * r_tail1).to_array(),
                )),
                ..Default::default()
            },
            // 3: tail_02
            json::Node {
                name: Some("tail_02".into()),
                children: Some(vec![json::Index::new(4)]),
                translation: Some([0.0, -0.2, -0.3]),
                rotation: Some(json::scene::UnitQuaternion(
                    (r_tail1.inverse() * r_tail2).to_array(),
                )),
                ..Default::default()
            },
            // 4: empty socket node `socket_tail_tip`
            json::Node {
                name: Some("socket_tail_tip".into()),
                translation: Some([0.0, 0.0, -0.1]),
                ..Default::default()
            },
            // 5: skinned mesh node
            json::Node {
                name: Some("creature_body".into()),
                mesh: Some(json::Index::new(0)),
                skin: Some(json::Index::new(0)),
                ..Default::default()
            },
        ];

        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let root = json::Root {
            asset: json::Asset {
                version: "2.0".into(),
                ..Default::default()
            },
            buffers: vec![json::Buffer {
                byte_length: USize64::from(bin.len()),
                extensions: None,
                extras: None,
                name: None,
                uri: None,
            }],
            buffer_views: views,
            accessors,
            materials: vec![json::Material {
                name: Some("chassis".into()),
                ..Default::default()
            }],
            meshes: vec![json::Mesh {
                name: Some("creature_body".into()),
                extras: mesh_extras,
                primitives: vec![json::mesh::Primitive {
                    attributes,
                    indices: Some(idx_acc),
                    material: Some(json::Index::new(0)),
                    mode: Valid(json::mesh::Mode::Triangles),
                    targets: Some(vec![
                        json::mesh::MorphTarget {
                            positions: Some(mt0_acc),
                            normals: None,
                            tangents: None,
                        },
                        json::mesh::MorphTarget {
                            positions: Some(mt1_acc),
                            normals: None,
                            tangents: None,
                        },
                    ]),
                    extensions: None,
                    extras: None,
                }],
                weights: Some(vec![0.0, 0.0]),
                extensions: None,
            }],
            nodes,
            skins: vec![json::Skin {
                inverse_bind_matrices: Some(ibm_acc),
                joints: vec![
                    json::Index::new(0),
                    json::Index::new(1),
                    json::Index::new(2),
                    json::Index::new(3),
                ],
                name: Some("creature_rig".into()),
                skeleton: Some(json::Index::new(0)),
                extensions: None,
                extras: None,
            }],
            scenes: vec![json::Scene {
                name: Some("Scene".into()),
                nodes: vec![json::Index::new(0), json::Index::new(5)],
                extensions: None,
                extras: None,
            }],
            scene: Some(json::Index::new(0)),
            ..Default::default()
        };

        let mut json_bytes = json::serialize::to_vec(&root).expect("serialize test glTF");
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        glb.extend_from_slice(&bin);
        glb
    }

    #[test]
    fn non_humanoid_gltf_compiles_round_trips_and_evaluates_cleanly() {
        let glb = build_non_humanoid_test_glb();
        let manifest = GltfPackManifest {
            name: Some("stylized-tailed-creature-v1".into()),
            license: Some("MIT".into()),
            regions: vec![
                RegionDef {
                    name: "chassis".into(),
                    legacy: None,
                },
                RegionDef {
                    name: "tail".into(),
                    legacy: None,
                },
            ],
            sliders: vec![SliderDef {
                name: "tail_length".into(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
                rule: SliderRule::Direct {
                    target: "tail_stretch".into(),
                    bias: 0.0,
                },
            }],
            height_policy: HeightPolicy::PreserveAuthored { ground_y: true },
            ..Default::default()
        };

        let pack = compile_gltf_slice(&glb, Some(&manifest), false).expect("compile glb");
        assert_eq!(pack.name, "stylized-tailed-creature-v1");
        // Welded 2 seam duplicates (verts 4 and 7 share positions with 0 and 3) -> 6 topo verts!
        assert_eq!(pack.mesh.positions.len(), 6);
        assert!(pack.mesh.uv_pool.len() >= 8);
        assert_eq!(pack.mesh.face_uvs.len(), 4);
        assert_eq!(pack.bones.len(), 4);
        assert_eq!(pack.bones[2].role, Some(BoneRole::Tail(0)));
        assert_eq!(pack.bones[3].role, Some(BoneRole::Tail(1)));

        // Round-trip through .bodypack v3 binary format.
        let bytes = encode_body_pack(&pack, true).expect("encode v3");
        let decoded = decode_body_pack(&bytes).expect("decode v3");

        // Evaluate neutral vs custom `tail_length = 1.0`.
        let mut spec = CharacterSpec::default();
        spec.phenotype.asymmetry = 0.0;
        let neutral = generate_character(&decoded, &spec, ashlar_people::BodyRegionMask::NONE)
            .expect("eval neutral");
        spec.sliders.insert("tail_length".into(), 1.0);
        let stretched = generate_character(&decoded, &spec, ashlar_people::BodyRegionMask::NONE)
            .expect("eval stretched");

        // Non-identity pelvis rotation preserved accurately!
        let expected_pelvis_rot = Quat::from_rotation_x(0.25);
        assert!(
            neutral.skeleton.bones[0]
                .world_rotation
                .dot(expected_pelvis_rot)
                .abs()
                > 0.999
        );
        // Custom socket auto-discovered from `socket_tail_tip` node!
        assert!(neutral.sockets.by_name("socket_tail_tip").is_some());
        // Split-seam UVs survived cleanly (both U=0.0 and U=1.0 present on render mesh!).
        assert!(neutral.body_mesh.uvs.iter().any(|uv| uv.x < 0.01));
        assert!(neutral.body_mesh.uvs.iter().any(|uv| uv.x > 0.99));
        // Custom slider moved tail tip by ~0.35 m along -Z!
        let min_z_neutral = neutral
            .body_mesh
            .positions
            .iter()
            .map(|p| p.z)
            .fold(f32::INFINITY, f32::min);
        let min_z_stretched = stretched
            .body_mesh
            .positions
            .iter()
            .map(|p| p.z)
            .fold(f32::INFINITY, f32::min);
        assert!(
            (min_z_neutral - min_z_stretched - 0.35).abs() < 1e-3,
            "tail slider should stretch by 0.35 m, got {}",
            min_z_neutral - min_z_stretched
        );
        // Runtime expression morph survived evaluation.
        assert!(
            neutral
                .body_mesh
                .morph_targets
                .iter()
                .any(|m| m.name == "jawOpen")
        );
    }

    #[test]
    fn non_humanoid_glb_cooks_end_to_end_through_people_workshop() {
        use ashlar_people::cooked::{CookedBody, CookedClip, CookedMotionBank, PersonRecipe};
        use ashlar_people_bake::{PeopleDetail, PeopleWorkshop};

        let glb = build_non_humanoid_test_glb();
        let manifest = GltfPackManifest {
            name: Some("stylized-tailed-creature-v1".into()),
            license: Some("MIT".into()),
            regions: vec![
                RegionDef {
                    name: "chassis".into(),
                    legacy: None,
                },
                RegionDef {
                    name: "tail".into(),
                    legacy: None,
                },
            ],
            sliders: vec![SliderDef {
                name: "tail_length".into(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
                rule: SliderRule::Direct {
                    target: "tail_stretch".into(),
                    bias: 0.0,
                },
            }],
            height_policy: HeightPolicy::PreserveAuthored { ground_y: true },
            ..Default::default()
        };

        // 1. Compile Blender-style non-humanoid GLB into `.bodypack` v3.
        let pack = compile_gltf_slice(&glb, Some(&manifest), false).expect("compile glb");
        let pack_bytes = encode_body_pack(&pack, true).expect("encode .bodypack v3");
        let decoded_pack = decode_body_pack(&pack_bytes).expect("decode .bodypack v3");

        // 2. Cook body via pure Bevy-free `ashlar-people-bake::PeopleWorkshop`.
        let workshop = PeopleWorkshop::new(decoded_pack, PeopleDetail::STREET);
        let mut spec = CharacterSpec::default();
        spec.phenotype.asymmetry = 0.0;
        spec.sliders.insert("tail_length".into(), 0.75);
        let cooked_body = workshop
            .cook_body(&spec, &[])
            .expect("cook non-humanoid body");

        // 3. Round-trip cooked `.body` v5 binary format.
        let body_bytes = cooked_body.to_bytes().expect("encode .body");
        let reloaded_body = CookedBody::from_bytes(&body_bytes).expect("decode .body");
        assert_eq!(reloaded_body.bones.len(), 4);
        assert!(
            !reloaded_body.drawn.meshes.is_empty()
                && reloaded_body
                    .drawn
                    .meshes
                    .iter()
                    .all(|m| !m.positions.is_empty())
        );

        // 4. Build and round-trip a shared compressed `.motion` bank + `.person` recipe.
        let bone_count = reloaded_body.bones.len();
        let frames = 12;
        let idle = CookedClip {
            name: "idle".into(),
            duration: 0.4,
            speed: 0.0,
            looped: true,
            bones: u16::try_from(bone_count).expect("small skeleton"),
            rotations: vec![[0.0, 0.0, 0.0, 1.0]; frames * bone_count],
            pelvis_offsets: vec![[0.0, 0.0, 0.0]; frames],
            travel: Vec::new(),
            contacts: Vec::new(),
        };
        let cooked_bank = CookedMotionBank {
            fits: reloaded_body.fit(),
            bones: reloaded_body.bones.iter().map(|b| b.name.clone()).collect(),
            clips: vec![idle],
        };
        let bank_bytes = cooked_bank.to_bytes().expect("encode .motion");
        let decoded_bank = CookedMotionBank::from_bytes(&bank_bytes).expect("decode .motion");
        assert_eq!(decoded_bank.clips.len(), 1);
        assert_eq!(decoded_bank.clips[0].name, "idle");
        assert_eq!(decoded_bank.bones.len(), 4);

        let recipe = PersonRecipe {
            body: "creature.body".into(),
            head: "creature.head".into(),
            motion_bank: Some("shared.motion".into()),
            garments: Vec::new(),
        };
        let recipe_bytes = recipe.to_bytes().expect("encode .person");
        let decoded_recipe = PersonRecipe::from_bytes(&recipe_bytes).expect("decode .person");
        assert_eq!(decoded_recipe, recipe);
    }
}
