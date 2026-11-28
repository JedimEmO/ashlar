//! CPU character evaluation pipeline: pack-declared slider & morph evaluation,
//! split-seam UV emission, Catmull-Clark LOD0 subdivision with exact linear
//! morph stencils, arbitrary-orientation skeleton fitting (`HeroRig` twist/eye/
//! jaw support), named socket & collider solving, region culling, and
//! `MikkTSpace` tangents.

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
};

use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use thiserror::Error;

use crate::{
    MAX_JOINTS, MAX_MORPH_TARGETS,
    hero_rig::ensure_hero_rig,
    mask::{BodyRegion, BodyRegionMask, RegionSet},
    material::{MaterialBinding, MaterialParam, PbrFallback},
    pack::{
        AuxMorphPolicy, AuxSubmeshTemplate, BodyPack, BoneRole, EyeTemplate, HeightPolicy,
        MorphCategory, SliderRule, SocketId, TwistDriver,
    },
    spec::{CharacterSpec, LodLevel, RigProfile},
    subdiv::{MorphSource, SubdividedCage, subdivide_catmull_clark_split_uv},
};

/// Errors produced during character evaluation.
#[derive(Debug, Error)]
pub enum EvalError {
    /// Pack exceeded Bevy's hard-coded `MAX_JOINTS` limit.
    #[error("skeleton has {0} bones, exceeding MAX_JOINTS ({MAX_JOINTS})")]
    TooManyBones(usize),
    /// Active runtime morph targets exceeded Bevy's `MAX_MORPH_TARGETS` limit.
    #[error(
        "character has {0} runtime morph targets, exceeding MAX_MORPH_TARGETS ({MAX_MORPH_TARGETS})"
    )]
    TooManyMorphTargets(usize),
    /// Canonical mesh or skeleton failed validation.
    #[error("canonical mesh attribute mismatch: {0}")]
    InvalidCanonicalMesh(String),
}

/// Baked triangle mesh ready for Bevy upload, cooking, or glTF export.
#[derive(Clone, Debug)]
pub struct BakedMesh {
    /// Human-readable mesh name.
    pub name: String,
    /// Vertex positions (metres, Y-up, +Z forward).
    pub positions: Vec<Vec3>,
    /// Unit vertex normals.
    pub normals: Vec<Vec3>,
    /// `MikkTSpace` vertex tangents (`xyz` = tangent, `w` = bitangent handedness ±1).
    pub tangents: Vec<Vec4>,
    /// Primary UV coordinates.
    pub uvs: Vec<Vec2>,
    /// Triangle indices.
    pub indices: Vec<u32>,
    /// Up to 4 joint indices per vertex.
    pub joint_indices: Vec<[u16; 4]>,
    /// Up to 4 normalized joint weights per vertex.
    pub joint_weights: Vec<[f32; 4]>,
    /// Runtime expression / corrective morph targets remapped to this mesh's vertices.
    pub morph_targets: Vec<RuntimeMorphTarget>,
    /// Material binding (key + parameter overrides + PBR fallback).
    pub material: MaterialBinding,
}

/// One live runtime morph target (dense position + normal deltas per vertex).
#[derive(Clone, Debug)]
pub struct RuntimeMorphTarget {
    /// Standardized `ARKit` / corrective / custom target name.
    pub name: String,
    /// Position delta per mesh vertex.
    pub position_deltas: Vec<Vec3>,
    /// Normal delta per mesh vertex.
    pub normal_deltas: Vec<Vec3>,
}

/// One auto-fitted bone in the character's rest skeleton.
#[derive(Clone, Debug)]
pub struct FittedBone {
    /// Bone name.
    pub name: String,
    /// Parent bone index (`None` for root).
    pub parent: Option<u16>,
    /// World-space rest position (joint pivot).
    pub world_position: Vec3,
    /// World-space tail position (for bone length and collider alignment).
    pub world_tail: Vec3,
    /// World-space rest orientation (`Quat::IDENTITY` for axis-aligned bind rigs).
    pub world_rotation: Quat,
    /// Rest-pose translation relative to parent bone's frame.
    pub local_translation: Vec3,
    /// Rest-pose rotation relative to parent bone's frame.
    pub local_rotation: Quat,
    /// Inverse bind matrix (`Mat4::from_rotation_translation(world_rotation, world_position).inverse()`).
    pub inverse_bind_matrix: Mat4,
    /// Optional semantic bone role from the `.bodypack`.
    pub role: Option<BoneRole>,
    /// Optional twist-bone driver rule.
    pub twist: Option<TwistDriver>,
}

/// Complete auto-fitted skeleton.
#[derive(Clone, Debug)]
pub struct FittedSkeleton {
    /// Bones in topological parent-before-child order.
    pub bones: Vec<FittedBone>,
}

impl FittedSkeleton {
    /// Look up a bone index by exact name.
    pub fn find_bone(&self, name: &str) -> Option<u16> {
        self.bones
            .iter()
            .position(|b| b.name == name)
            .map(|i| i as u16)
    }

    /// Look up a bone index by semantic [`BoneRole`].
    pub fn find_role(&self, role: &BoneRole) -> Option<u16> {
        self.bones
            .iter()
            .position(|b| b.role.as_ref() == Some(role))
            .map(|i| i as u16)
    }

    /// Look up the first matching bone index from a list of candidate aliases
    /// (e.g. `["spine_03", "chest"]` or `["lowerarm_l", "forearm_l"]`).
    pub fn find_any_bone(&self, candidates: &[&str]) -> Option<u16> {
        for &name in candidates {
            if let Some(idx) = self.find_bone(name) {
                return Some(idx);
            }
        }
        None
    }

    /// Return all inverse bind matrices in bone order.
    pub fn inverse_bind_matrices(&self) -> Vec<Mat4> {
        self.bones.iter().map(|b| b.inverse_bind_matrix).collect()
    }
}

/// Solved transform for one attachment socket (canonical or pack-declared).
#[derive(Clone, Debug)]
pub struct SolvedSocket {
    /// Pack-unique socket node name (e.g. `"socket_hand_grip_r"`, `"socket_horn_l"`).
    pub name: String,
    /// Optional canonical humanoid [`SocketId`] alias.
    pub id: Option<SocketId>,
    /// Parent bone index this socket rides on.
    pub parent_bone: u16,
    /// Rest-pose world translation.
    pub world_translation: Vec3,
    /// Rest-pose world orientation.
    pub world_rotation: Quat,
    /// Translation relative to `parent_bone` (for Bevy/glTF parenting).
    pub local_translation: Vec3,
    /// Rotation relative to `parent_bone`.
    pub local_rotation: Quat,
}

/// Table of all solved sockets on a generated character.
#[derive(Clone, Debug, Default)]
pub struct SocketTable {
    /// Standard humanoid sockets indexed by [`SocketId`].
    pub sockets: BTreeMap<SocketId, SolvedSocket>,
    /// All sockets (standard and custom pack-declared) indexed by socket name.
    pub named: BTreeMap<String, SolvedSocket>,
}

impl SocketTable {
    /// Retrieve a solved standard humanoid socket by [`SocketId`].
    pub fn get(&self, id: SocketId) -> Option<&SolvedSocket> {
        self.sockets.get(&id)
    }

    /// Retrieve any solved socket by name (with or without `"socket_"` prefix).
    pub fn by_name(&self, name: &str) -> Option<&SolvedSocket> {
        self.named
            .get(name)
            .or_else(|| self.named.get(&format!("socket_{name}")))
    }

    /// Iterate over every solved socket (standard and custom) in deterministic name order.
    pub fn all(&self) -> impl Iterator<Item = &SolvedSocket> {
        self.named.values()
    }
}

/// Auto-fitted capsule collider derived from a skeleton bone and deformed body vertices.
#[derive(Clone, Debug)]
pub struct BodyCollider {
    /// Collider identifier (e.g. `"chest"`, `"thigh_l"`).
    pub name: String,
    /// Bone index this capsule follows.
    pub bone: u16,
    /// Capsule start point in character rest space.
    pub start: Vec3,
    /// Capsule end point in character rest space.
    pub end: Vec3,
    /// Fitted surface radius in metres.
    pub radius: f32,
}

/// Solved eyeball anchor (center + radius + parent bone) in deformed character space.
#[derive(Clone, Copy, Debug)]
pub struct EyeAnchor {
    /// Eyeball center in character rest space.
    pub center: Vec3,
    /// Fitted eyeball sphere radius in metres.
    pub radius: f32,
    /// Parent skeleton bone index (`eye_l`/`eye_r` under `HeroRig`, or `head`).
    pub bone: u16,
}

/// Output of baking a [`CharacterSpec`] against a [`BodyPack`].
#[derive(Clone, Debug)]
pub struct GeneratedCharacter {
    /// Input specification.
    pub spec: CharacterSpec,
    /// Full (unculled) deformed canonical vertex positions.
    pub deformed_canonical_positions: Vec<Vec3>,
    /// Final culled, optionally subdivided, triangulated skin mesh.
    pub body_mesh: BakedMesh,
    /// The region of each triangle of `body_mesh`, in the order of its indices.
    pub body_regions: Vec<BodyRegion>,
    /// Pack-declared region index of each triangle of `body_mesh`.
    pub body_region_ids: Vec<u16>,
    /// Auxiliary anatomical meshes (e.g. teeth, tongue, eyes, claws) deformed with the body.
    pub aux_meshes: Vec<BakedMesh>,
    /// Solved left & right eyeball anchors (`[left, right]`) if defined by the pack.
    pub eyes: Option<[EyeAnchor; 2]>,
    /// Auto-fitted skeleton.
    pub skeleton: FittedSkeleton,
    /// Solved landmark-anchored equipment sockets.
    pub sockets: SocketTable,
    /// Auto-fitted anatomical capsule colliders.
    pub colliders: Vec<BodyCollider>,
    /// Active occlusion mask that was applied when culling `body_mesh`.
    pub hidden_regions: BodyRegionMask,
}

/// Highest-impact `ARKit` expressions kept on high-poly `Lod0Hero` meshes (~53k verts)
/// so the GPU morph storage slab stays well under wgpu's 128 MiB binding limit while
/// preserving jaw, tongue, lip, eye-gaze, and brow fidelity.
const HERO_CORE_ARKIT: &[&str] = &[
    "jawOpen",
    "jawForward",
    "jawLeft",
    "jawRight",
    "mouthClose",
    "tongueOut",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthPucker",
    "mouthFunnel",
    "eyeBlinkLeft",
    "eyeBlinkRight",
    "eyeWideLeft",
    "eyeWideRight",
    "eyeSquintLeft",
    "eyeSquintRight",
    "eyeLookUpLeft",
    "eyeLookUpRight",
    "eyeLookDownLeft",
    "eyeLookDownRight",
    "eyeLookInLeft",
    "eyeLookInRight",
    "eyeLookOutLeft",
    "eyeLookOutRight",
    "browInnerUp",
    "browOuterUpLeft",
    "browOuterUpRight",
    "browDownLeft",
    "browDownRight",
    "cheekPuff",
    "cheekSquintLeft",
    "cheekSquintRight",
    "noseSneerLeft",
    "noseSneerRight",
];

/// Share of `face.eye_size_incr` applied when `FaceSculptSpec::eye_size` is 0.
const NEUTRAL_EYE_SIZE: f32 = 0.3;

/// Default neck-blend distances when a pack has no explicit `head_swap` spec.
const NECK_HELD_M: f32 = 0.015;
const NECK_FREE_M: f32 = 0.07;

/// Bake a [`CharacterSpec`] against `pack`, culling faces matching `hidden_regions`.
pub fn generate_character(
    pack: &BodyPack,
    spec: &CharacterSpec,
    hidden_regions: BodyRegionMask,
) -> Result<GeneratedCharacter, EvalError> {
    generate(pack, spec, None, hidden_regions, None)
}

/// Bake a [`CharacterSpec`] against `pack`, culling faces matching an open
/// pack-declared [`RegionSet`].
pub fn generate_character_with_region_set(
    pack: &BodyPack,
    spec: &CharacterSpec,
    hidden_region_set: RegionSet,
) -> Result<GeneratedCharacter, EvalError> {
    generate(
        pack,
        spec,
        None,
        BodyRegionMask::NONE,
        Some(hidden_region_set),
    )
}

/// Bake the body `body` describes with the head of the person `head` describes on it.
///
/// The head and neck regions declared by `pack.head_swap` (or
/// [`BodyRegionMask::HEAD_AND_NECK`]) take the shape `head` gives them at the
/// body's height, set where the body's head is, blending smoothly down the neck
/// into the body. Vertices held to the body keep the exact normals and tangents
/// of the plain body on both `Lod1Gameplay` and `Lod0Hero`.
pub fn generate_character_with_head(
    pack: &BodyPack,
    body: &CharacterSpec,
    head: &CharacterSpec,
    hidden_regions: BodyRegionMask,
) -> Result<GeneratedCharacter, EvalError> {
    generate(pack, body, Some(head), hidden_regions, None)
}

/// Deformed rest positions, height scale, and any resting expression morph
/// weights that were baked via `spec.sculpt_overrides`.
struct DeformedRest {
    positions: Vec<Vec3>,
    height_scale: f32,
    baked_expr_weights: BTreeMap<String, f32>,
}

fn deform(pack: &BodyPack, spec: &CharacterSpec) -> DeformedRest {
    let cm = &pack.mesh;
    let mut deformed = cm.positions.clone();
    let weights = resolve_identity_weights(pack, spec);
    let mut baked_expr_weights = BTreeMap::new();
    for morph in &pack.morphs {
        let is_override = spec.sculpt_overrides.contains_key(morph.name.as_str());
        if morph.category != MorphCategory::Identity && !is_override {
            continue;
        }
        if let Some(&w) = weights.get(morph.name.as_str())
            && w.abs() > 1e-5
        {
            if morph.category != MorphCategory::Identity {
                baked_expr_weights.insert(morph.name.clone(), w);
            }
            for &delta in &morph.deltas {
                if let Some(pos) = deformed.get_mut(delta.vertex as usize) {
                    *pos += morph.decode_delta(delta) * w;
                }
            }
        }
    }

    if spec.phenotype.asymmetry > 1e-4 {
        apply_subtle_asymmetry(&mut deformed, spec.seed, spec.phenotype.asymmetry);
    }

    let height_scale = apply_height_policy(
        &mut deformed,
        &cm.quads,
        pack.height_policy,
        spec.phenotype.height_m,
    );

    crate::figure::fit_missing_targets(pack, spec, &mut deformed);
    DeformedRest {
        positions: deformed,
        height_scale,
        baked_expr_weights,
    }
}

/// Puts the head and neck `theirs` gives the pack's vertices onto `deformed`,
/// returning `(reach, head_height_scale, head_baked_expr_weights)`.
fn put_head(
    pack: &BodyPack,
    deformed: &mut [Vec3],
    theirs: &CharacterSpec,
) -> (Vec<f32>, f32, BTreeMap<String, f32>) {
    let head_rest = deform(pack, theirs);
    let head_bone_idx = pack
        .head_swap
        .as_ref()
        .and_then(|hs| hs.head_bone)
        .or_else(|| pack.bone_by_role(&BoneRole::Head))
        .or_else(|| {
            pack.bones
                .iter()
                .position(|b| b.name == "head")
                .map(|i| i as u16)
        });
    let shift = head_bone_idx
        .and_then(|idx| pack.bones.get(idx as usize))
        .map_or(Vec3::ZERO, |bone| {
            bone.head.evaluate(&head_rest.positions) - bone.head.evaluate(deformed)
        });
    let reach = head_reach(pack, deformed);
    for ((position, target), &r) in deformed.iter_mut().zip(&head_rest.positions).zip(&reach) {
        if r > 0.0 {
            *position += (*target - shift - *position) * r;
        }
    }
    (reach, head_rest.height_scale, head_rest.baked_expr_weights)
}

/// How much each canonical vertex takes the head's shape (`0.0` on body & neck
/// collar edge + 1-ring + `held_m`, smoothstepping to `1.0` at `free_m`).
#[allow(clippy::too_many_lines)]
fn head_reach(pack: &BodyPack, positions: &[Vec3]) -> Vec<f32> {
    use std::{cmp::Reverse, collections::BinaryHeap};

    let cm = &pack.mesh;
    let count = positions.len();
    let (held_m, free_m, head_set) = if let Some(hs) = &pack.head_swap {
        let mut set = RegionSet::NONE;
        for &r in &hs.head_regions {
            set = set.with(r);
        }
        (hs.held_m, hs.free_m.max(hs.held_m + 1e-4), Some(set))
    } else {
        (NECK_HELD_M, NECK_FREE_M, None)
    };

    let mut in_head = vec![false; count];
    let mut on_body = vec![false; count];
    let mut edges: Vec<Vec<u32>> = vec![Vec::new(); count];
    for (fi, quad) in cm.quads.iter().enumerate() {
        let face_in_head = if let Some(set) = head_set {
            let rid = cm
                .face_region_ids
                .get(fi)
                .copied()
                .unwrap_or_else(|| u16::from(cm.face_regions[fi] as u8));
            set.contains(rid)
        } else {
            BodyRegionMask::HEAD_AND_NECK.contains(cm.face_regions[fi])
        };
        let corners: &[u32] = if quad[2] == quad[3] {
            &quad[..3]
        } else {
            &quad[..]
        };
        for (at, &vertex) in corners.iter().enumerate() {
            let Some(slot) = in_head.get_mut(vertex as usize) else {
                continue;
            };
            if face_in_head {
                *slot = true;
                let next = corners[(at + 1) % corners.len()];
                if (next as usize) < count && next != vertex {
                    edges[vertex as usize].push(next);
                    edges[next as usize].push(vertex);
                }
            } else {
                on_body[vertex as usize] = true;
            }
        }
    }
    for adj in &mut edges {
        adj.sort_unstable();
        adj.dedup();
    }

    let mut distance = vec![f32::INFINITY; count];
    let mut queue = BinaryHeap::new();
    for vertex in 0..count {
        if in_head[vertex] && on_body[vertex] {
            for &held in std::iter::once(&(vertex as u32)).chain(&edges[vertex]) {
                if distance[held as usize] > 0.0 {
                    distance[held as usize] = 0.0;
                    queue.push(Reverse((0_u32, held)));
                }
            }
        }
    }
    while let Some(Reverse((bits, vertex))) = queue.pop() {
        let here = f32::from_bits(bits);
        if here > distance[vertex as usize] {
            continue;
        }
        for &next in &edges[vertex as usize] {
            let there = here + positions[vertex as usize].distance(positions[next as usize]);
            if there < distance[next as usize] {
                distance[next as usize] = there;
                queue.push(Reverse((there.to_bits(), next)));
            }
        }
    }
    let mut reach: Vec<f32> = (0..count)
        .map(|vertex| {
            if !in_head[vertex] || on_body[vertex] {
                return 0.0;
            }
            let t = ((distance[vertex] - held_m) / (free_m - held_m)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        })
        .collect();

    // Helper vertices (teeth, tongue, eyes) follow the nearest skin vertex via a
    // 3D spatial hash grid instead of an O(V_helper * V_skin) brute-force scan.
    let cell_size = 0.03_f32;
    let inv_cell = 1.0 / cell_size;
    let cell_of = |p: Vec3| -> [i32; 3] {
        [
            (p.x * inv_cell).floor() as i32,
            (p.y * inv_cell).floor() as i32,
            (p.z * inv_cell).floor() as i32,
        ]
    };
    let mut skin_verts = Vec::new();
    let mut grid: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
    for vertex in 0..count {
        if in_head[vertex] || on_body[vertex] {
            skin_verts.push(vertex);
            grid.entry(cell_of(positions[vertex]))
                .or_default()
                .push(vertex);
        }
    }
    for vertex in 0..count {
        if in_head[vertex] || on_body[vertex] {
            continue;
        }
        let here = positions[vertex];
        let [cx, cy, cz] = cell_of(here);
        let mut best: Option<(usize, f32)> = None;
        for radius in [1_i32, 2, 4] {
            for dx in -radius..=radius {
                for dy in -radius..=radius {
                    for dz in -radius..=radius {
                        if let Some(bucket) = grid.get(&[cx + dx, cy + dy, cz + dz]) {
                            for &sv in bucket {
                                let d2 = positions[sv].distance_squared(here);
                                if best.is_none_or(|(_, bd)| d2 < bd) {
                                    best = Some((sv, d2));
                                }
                            }
                        }
                    }
                }
            }
            if best.is_some() {
                break;
            }
        }
        if let Some((nearest, _)) = best {
            reach[vertex] = reach[nearest];
        } else if let Some(&nearest) = skin_verts.iter().min_by(|&&a, &&b| {
            positions[a]
                .distance_squared(here)
                .total_cmp(&positions[b].distance_squared(here))
        }) {
            reach[vertex] = reach[nearest];
        }
    }
    reach
}

/// Rest skin mesh intermediate built from surviving quads (reused cleanly for
/// both primary output and single-pass plain-body neck-seam reference).
struct RestSkinMesh {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    tangents: Vec<Vec4>,
    uvs: Vec<Vec2>,
    joint_indices: Vec<[u16; 4]>,
    joint_weights: Vec<[f32; 4]>,
    indices: Vec<u32>,
    body_regions: Vec<BodyRegion>,
    body_region_ids: Vec<u16>,
    /// Maps each render vertex -> subdivided/working topological vertex index.
    render_to_work: Vec<u32>,
    /// Deterministic `(work_topo_idx, uv_slot_or_dup_id)` key invariant between
    /// plain body and head-swapped body (zero bitwise float dependence).
    render_keys: Vec<(u32, u32)>,
    /// Welded surface topology before UV-seam splitting (for seamless morph normals).
    welded_indices: Vec<u32>,
    welded_count: usize,
    welded_normals: Vec<Vec3>,
    cut_from: Vec<u32>,
    subdiv: Option<SubdividedCage>,
}

#[allow(clippy::too_many_lines)]
fn build_rest_skin_mesh(
    pack: &BodyPack,
    deformed: &[Vec3],
    lod: LodLevel,
    surviving_quads: &[[u32; 4]],
    surviving_regions: &[BodyRegion],
    surviving_region_ids: &[u16],
    surviving_face_uvs: &[[u32; 4]],
) -> RestSkinMesh {
    let cm = &pack.mesh;
    let has_split_uvs = !cm.uv_pool.is_empty() && surviving_face_uvs.len() == surviving_quads.len();

    let subdiv = if lod == LodLevel::Lod0Hero && !surviving_quads.is_empty() {
        Some(subdivide_catmull_clark_split_uv(
            deformed,
            &cm.uvs,
            &cm.uv_pool,
            if has_split_uvs {
                surviving_face_uvs
            } else {
                &[]
            },
            &cm.joint_indices,
            &cm.joint_weights,
            surviving_quads,
            surviving_regions,
            surviving_region_ids,
        ))
    } else {
        None
    };

    let (
        work_positions,
        work_uvs,
        work_uv_pool,
        work_face_uvs,
        work_joints,
        work_weights,
        work_quads,
        work_regions,
        work_region_ids,
    ): (
        &[Vec3],
        &[Vec2],
        &[Vec2],
        &[[u32; 4]],
        &[[u16; 4]],
        &[[f32; 4]],
        &[[u32; 4]],
        &[BodyRegion],
        &[u16],
    ) = if let Some(sub) = &subdiv {
        (
            &sub.positions,
            &sub.uvs,
            &sub.uv_pool,
            &sub.face_uvs,
            &sub.joint_indices,
            &sub.joint_weights,
            &sub.quads,
            &sub.face_regions,
            &sub.face_region_ids,
        )
    } else {
        (
            deformed,
            &cm.uvs,
            &cm.uv_pool,
            if has_split_uvs {
                surviving_face_uvs
            } else {
                &[]
            },
            &cm.joint_indices,
            &cm.joint_weights,
            surviving_quads,
            surviving_regions,
            surviving_region_ids,
        )
    };

    let split_active = !work_uv_pool.is_empty() && work_face_uvs.len() == work_quads.len();

    // First build the welded topological triangle mesh (continuous normals across UV seams).
    let mut topo_to_welded: Vec<Option<u32>> = vec![None; work_positions.len()];
    let mut welded_positions = Vec::with_capacity(work_positions.len());
    let mut welded_indices = Vec::with_capacity(work_quads.len() * 6);
    let mut body_regions = Vec::with_capacity(work_quads.len() * 2);
    let mut body_region_ids = Vec::with_capacity(work_quads.len() * 2);

    let mut get_welded = |work_idx: u32| -> u32 {
        if let Some(w) = topo_to_welded[work_idx as usize] {
            return w;
        }
        let w = welded_positions.len() as u32;
        topo_to_welded[work_idx as usize] = Some(w);
        welded_positions.push(work_positions[work_idx as usize]);
        w
    };

    for (fi, &quad) in work_quads.iter().enumerate() {
        let wa = get_welded(quad[0]);
        let wb = get_welded(quad[1]);
        let wc = get_welded(quad[2]);
        welded_indices.extend_from_slice(&[wa, wb, wc]);
        body_regions.push(work_regions[fi]);
        body_region_ids.push(work_region_ids[fi]);
        if quad[2] != quad[3] {
            let wd = get_welded(quad[3]);
            welded_indices.extend_from_slice(&[wa, wc, wd]);
            body_regions.push(work_regions[fi]);
            body_region_ids.push(work_region_ids[fi]);
        }
    }
    let welded_normals = compute_smooth_normals(&welded_positions, &welded_indices);
    let welded_count = welded_positions.len();

    if split_active {
        // Native `.bodypack` v3 path: split vertices strictly by `(work_topo_idx, uv_idx)`.
        // Zero heuristic seam repair needed!
        let mut pair_to_render: HashMap<(u32, u32), u32> =
            HashMap::with_capacity(welded_count + welded_count / 8);
        let mut positions = Vec::with_capacity(welded_count);
        let mut normals = Vec::with_capacity(welded_count);
        let mut uvs = Vec::with_capacity(welded_count);
        let mut joint_indices = Vec::with_capacity(welded_count);
        let mut joint_weights = Vec::with_capacity(welded_count);
        let mut render_to_work = Vec::with_capacity(welded_count);
        let mut render_keys = Vec::with_capacity(welded_count);
        let mut cut_from = Vec::with_capacity(welded_count);
        let mut indices = Vec::with_capacity(welded_indices.len());

        let mut get_render = |work_idx: u32, uv_idx: u32| -> u32 {
            let key = (work_idx, uv_idx);
            if let Some(&r) = pair_to_render.get(&key) {
                return r;
            }
            let r = positions.len() as u32;
            pair_to_render.insert(key, r);
            let w_idx = topo_to_welded[work_idx as usize].unwrap_or(0);
            positions.push(work_positions[work_idx as usize]);
            normals.push(welded_normals[w_idx as usize]);
            uvs.push(work_uv_pool[uv_idx as usize]);
            joint_indices.push(work_joints[work_idx as usize]);
            joint_weights.push(normalize_weights(work_weights[work_idx as usize]));
            render_to_work.push(work_idx);
            render_keys.push(key);
            cut_from.push(w_idx);
            r
        };

        for (fi, &quad) in work_quads.iter().enumerate() {
            let fq = work_face_uvs[fi];
            let a = get_render(quad[0], fq[0]);
            let b = get_render(quad[1], fq[1]);
            let c = get_render(quad[2], fq[2]);
            indices.extend_from_slice(&[a, b, c]);
            if quad[2] != quad[3] {
                let d = get_render(quad[3], fq[3]);
                indices.extend_from_slice(&[a, c, d]);
            }
        }
        let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
        return RestSkinMesh {
            positions,
            normals,
            tangents,
            uvs,
            joint_indices,
            joint_weights,
            indices,
            body_regions,
            body_region_ids,
            render_to_work,
            render_keys,
            welded_indices,
            welded_count,
            welded_normals,
            cut_from,
            subdiv,
        };
    }

    // Legacy v2 fallback path (1 UV per vertex -> heuristic seam_repair).
    let mut positions = welded_positions;
    let mut normals = welded_normals.clone();
    let mut uvs = vec![Vec2::ZERO; welded_count];
    let mut joint_indices = vec![[0u16; 4]; welded_count];
    let mut joint_weights = vec![[1.0, 0.0, 0.0, 0.0]; welded_count];
    let mut render_to_work = vec![0u32; welded_count];
    let mut render_keys = vec![(0u32, 0u32); welded_count];
    let mut cut_from: Vec<u32> = (0..welded_count as u32).collect();

    for (work_idx, opt_w) in topo_to_welded.iter().enumerate() {
        if let Some(w) = *opt_w {
            let wi = w as usize;
            uvs[wi] = work_uvs[work_idx];
            joint_indices[wi] = work_joints[work_idx];
            joint_weights[wi] = normalize_weights(work_weights[work_idx]);
            render_to_work[wi] = work_idx as u32;
            render_keys[wi] = (work_idx as u32, 0);
        }
    }

    let mut indices = welded_indices.clone();
    let max_density = seam_density_bound(&positions, &uvs, &indices);
    let on_seam = seam_vertices(&positions, &uvs, &indices, max_density);
    for (tri_idx, tri) in indices.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let corners = tri.map(|i| (positions[i as usize], uvs[i as usize]));
        let stray = tri.map(|i| on_seam[i as usize]);
        let Some(moved) = seam_repair(corners, stray, max_density) else {
            continue;
        };
        for (slot, target_uv) in moved.into_iter().enumerate() {
            let Some(target_uv) = target_uv else {
                continue;
            };
            let orig = tri[slot] as usize;
            let dup_idx = positions.len() as u32;
            positions.push(positions[orig]);
            normals.push(normals[orig]);
            uvs.push(target_uv);
            joint_indices.push(joint_indices[orig]);
            joint_weights.push(joint_weights[orig]);
            let work = render_to_work[orig];
            render_to_work.push(work);
            // Deterministic seam-duplicate key using `(work_topo_idx, 1 + tri_idx * 3 + slot)`.
            render_keys.push((work, 1 + (tri_idx as u32) * 3 + (slot as u32)));
            cut_from.push(cut_from[orig]);
            tri[slot] = dup_idx;
        }
    }
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    RestSkinMesh {
        positions,
        normals,
        tangents,
        uvs,
        joint_indices,
        joint_weights,
        indices,
        body_regions,
        body_region_ids,
        render_to_work,
        render_keys,
        welded_indices,
        welded_count,
        welded_normals,
        cut_from,
        subdiv,
    }
}

#[allow(clippy::too_many_lines)]
fn generate(
    base_pack: &BodyPack,
    spec: &CharacterSpec,
    head: Option<&CharacterSpec>,
    hidden_regions: BodyRegionMask,
    hidden_region_set: Option<RegionSet>,
) -> Result<GeneratedCharacter, EvalError> {
    // Honor RigProfile::HeroRig by ensuring twist/jaw/eye bones exist when requested.
    let pack: Cow<'_, BodyPack> = if spec.rig == RigProfile::HeroRig
        && !base_pack
            .bones
            .iter()
            .any(|b| b.role == Some(BoneRole::Twist))
    {
        let mut upgraded = base_pack.clone();
        ensure_hero_rig(&mut upgraded);
        Cow::Owned(upgraded)
    } else {
        Cow::Borrowed(base_pack)
    };
    let pack = pack.as_ref();

    let cm = &pack.mesh;
    let v_count = cm.positions.len();
    if cm.uvs.len() != v_count
        || cm.joint_indices.len() != v_count
        || cm.joint_weights.len() != v_count
    {
        return Err(EvalError::InvalidCanonicalMesh(
            "vertex attribute arrays have unequal lengths".into(),
        ));
    }
    if cm.quads.len() != cm.face_regions.len() {
        return Err(EvalError::InvalidCanonicalMesh(
            "quad count does not match face_regions count".into(),
        ));
    }
    if pack.bones.len() > MAX_JOINTS {
        return Err(EvalError::TooManyBones(pack.bones.len()));
    }

    // 1 to 3. Identity morphs, asymmetry, height and figure fitting for the body.
    let body_rest = deform(pack, spec);
    let body_positions = body_rest.positions;
    let mut deformed = body_positions.clone();

    // 4. Solve landmark-driven skeleton, sockets, and colliders on the body.
    let skeleton = fit_skeleton(pack, &deformed)?;
    let sockets = fit_sockets(pack, &deformed, &skeleton);
    let colliders = fit_colliders(pack, &deformed, &skeleton);

    // Optional head swap: check whether the head spec genuinely differs on head-shaping fields.
    let head_differs = head.is_some_and(|h| {
        let mut norm_h = h.clone();
        norm_h.phenotype.height_m = spec.phenotype.height_m;
        norm_h.rig = spec.rig;
        norm_h.lod = spec.lod;
        norm_h != *spec
    });

    let (active_spec, head_reach_opt, morph_height_scale, baked_expr_weights) = if head_differs {
        let h = head.expect("head_differs implies head is Some");
        let mut theirs = h.clone();
        theirs.phenotype.height_m = spec.phenotype.height_m;
        theirs.rig = spec.rig;
        theirs.lod = spec.lod;
        let (reach, head_scale, head_baked) = put_head(pack, &mut deformed, &theirs);
        (theirs, Some(reach), head_scale, head_baked)
    } else if let Some(h) = head {
        let mut theirs = h.clone();
        theirs.phenotype.height_m = spec.phenotype.height_m;
        theirs.rig = spec.rig;
        theirs.lod = spec.lod;
        (
            theirs,
            None,
            body_rest.height_scale,
            body_rest.baked_expr_weights,
        )
    } else {
        (
            spec.clone(),
            None,
            body_rest.height_scale,
            body_rest.baked_expr_weights,
        )
    };

    let eyes = pack
        .eyes
        .as_ref()
        .map(|[l, r]| [fit_eye(l, &deformed), fit_eye(r, &deformed)]);

    // 5. Filter surviving (unculled) quads by RegionSet or legacy BodyRegionMask.
    let mut surviving_quads = Vec::with_capacity(cm.quads.len());
    let mut surviving_regions = Vec::with_capacity(cm.quads.len());
    let mut surviving_region_ids = Vec::with_capacity(cm.quads.len());
    let mut surviving_face_uvs = Vec::with_capacity(cm.face_uvs.len());
    let has_face_uvs = cm.face_uvs.len() == cm.quads.len();

    for (fi, (&q, &r)) in cm.quads.iter().zip(&cm.face_regions).enumerate() {
        let rid = cm
            .face_region_ids
            .get(fi)
            .copied()
            .unwrap_or_else(|| u16::from(r as u8));
        let culled = if let Some(set) = hidden_region_set {
            set.contains(rid)
        } else {
            hidden_regions.contains(r)
        };
        if !culled {
            surviving_quads.push(q);
            surviving_regions.push(r);
            surviving_region_ids.push(rid);
            if has_face_uvs {
                surviving_face_uvs.push(cm.face_uvs[fi]);
            }
        }
    }

    // 6-7. Build rest skin mesh (split-seam natively or legacy seam_repair) + normals/tangents.
    let mut skin = build_rest_skin_mesh(
        pack,
        &deformed,
        active_spec.lod,
        &surviving_quads,
        &surviving_regions,
        &surviving_region_ids,
        &surviving_face_uvs,
    );

    // Where another's head leaves the body as it is, copy normals & tangents from
    // the plain body by deterministic `(work_topo_idx, uv_key)` (works on BOTH
    // Lod1Gameplay and Lod0Hero without bitwise float matching and without re-running morphs!).
    if let Some(reach) = &head_reach_opt {
        let plain = build_rest_skin_mesh(
            pack,
            &body_positions,
            active_spec.lod,
            &surviving_quads,
            &surviving_regions,
            &surviving_region_ids,
            &surviving_face_uvs,
        );
        let mut plain_by_key: HashMap<(u32, u32), (Vec3, Vec4)> =
            HashMap::with_capacity(plain.positions.len());
        for (vi, &k) in plain.render_keys.iter().enumerate() {
            plain_by_key
                .entry(k)
                .or_insert((plain.normals[vi], plain.tangents[vi]));
        }
        let mut plain_by_work: HashMap<u32, (Vec3, Vec4)> =
            HashMap::with_capacity(plain.positions.len());
        for (vi, &w) in plain.render_to_work.iter().enumerate() {
            plain_by_work
                .entry(w)
                .or_insert((plain.normals[vi], plain.tangents[vi]));
        }
        let held_at = |canonical: u32| reach.get(canonical as usize).is_some_and(|r| *r == 0.0);
        for (vi, (&work, &rkey)) in skin
            .render_to_work
            .iter()
            .zip(&skin.render_keys)
            .enumerate()
        {
            let is_held = match &skin.subdiv {
                None => held_at(work),
                Some(sub) => match sub.morph_sources[work as usize] {
                    MorphSource::Vertex(v) => held_at(v),
                    MorphSource::Edge(a, b) => held_at(a) && held_at(b),
                    MorphSource::Face(q) => q.iter().all(|&v| held_at(v)),
                },
            };
            if is_held
                && let Some(&(normal, tangent)) =
                    plain_by_key.get(&rkey).or_else(|| plain_by_work.get(&work))
            {
                skin.normals[vi] = normal;
                skin.tangents[vi] = tangent;
            }
        }
    }

    // 8. Transfer runtime Expression & Corrective morph targets onto surviving/subdivided vertices.
    let filter_hero = active_spec.lod == LodLevel::Lod0Hero && skin.positions.len() > 20_000;
    let mut morph_targets = Vec::new();
    let mut coarse_scratch = vec![Vec3::ZERO; v_count];
    for morph in &pack.morphs {
        if morph.category == MorphCategory::Identity {
            continue;
        }
        if filter_hero && !HERO_CORE_ARKIT.contains(&morph.name.as_str()) {
            continue;
        }
        // Avoid double-applying resting sculpt_overrides baked into rest positions
        // (e.g. AdultBase's eyeBlinkLeft = 0.036 -> runtime 1.0 reaches 1.0, not 1.036).
        let baked_w = baked_expr_weights
            .get(morph.name.as_str())
            .copied()
            .unwrap_or(0.0);
        let remaining_scale = if baked_w > 0.0 && baked_w < 1.0 {
            1.0 - baked_w
        } else {
            1.0
        };
        let delta_scale = morph_height_scale * remaining_scale;

        coarse_scratch.fill(Vec3::ZERO);
        for &delta in &morph.deltas {
            if let Some(slot) = coarse_scratch.get_mut(delta.vertex as usize) {
                *slot = morph.decode_delta(delta) * delta_scale;
            }
        }

        // Subdivide deltas with the exact Catmull-Clark linear stencil on Lod0Hero.
        let work_deltas: Cow<'_, [Vec3]> = if let Some(sub) = &skin.subdiv {
            Cow::Owned(sub.apply_morph_stencil(&coarse_scratch))
        } else {
            Cow::Borrowed(&coarse_scratch)
        };

        let mut pos_deltas = vec![Vec3::ZERO; skin.positions.len()];
        let mut any_hit = false;
        for (render_idx, &work_idx) in skin.render_to_work.iter().enumerate() {
            let d = work_deltas[work_idx as usize];
            if d.length_squared() > 1e-10 {
                pos_deltas[render_idx] = d;
                any_hit = true;
            }
        }

        // Compute morph normal deltas over the continuous welded surface, then map
        // to split-seam render vertices via `cut_from`.
        let normal_deltas = if any_hit {
            let mut welded_morphed = vec![Vec3::ZERO; skin.welded_count];
            let mut welded_set = vec![false; skin.welded_count];
            for (vi, &w_idx) in skin.cut_from.iter().enumerate() {
                let wi = w_idx as usize;
                if !welded_set[wi] {
                    welded_morphed[wi] = skin.positions[vi] + pos_deltas[vi];
                    welded_set[wi] = true;
                }
            }
            let morphed_normals = compute_smooth_normals(&welded_morphed, &skin.welded_indices);
            skin.cut_from
                .iter()
                .map(|&from| morphed_normals[from as usize] - skin.welded_normals[from as usize])
                .collect()
        } else {
            vec![Vec3::ZERO; skin.positions.len()]
        };

        morph_targets.push(RuntimeMorphTarget {
            name: morph.name.clone(),
            position_deltas: pos_deltas,
            normal_deltas,
        });
    }

    if morph_targets.len() > MAX_MORPH_TARGETS {
        return Err(EvalError::TooManyMorphTargets(morph_targets.len()));
    }

    let skin_material = MaterialBinding::new(
        "skin:human",
        PbrFallback {
            base_color: active_spec.appearance.skin_albedo_linear(),
            metallic: 0.0,
            roughness: active_spec.appearance.skin_roughness.clamp(0.25, 0.85),
            ior: 1.4,
            clearcoat: 0.05,
            clearcoat_roughness: 0.45,
        },
    )
    .with_param(
        "melanin",
        MaterialParam::Float(active_spec.appearance.melanin),
    )
    .with_param(
        "hemoglobin",
        MaterialParam::Float(active_spec.appearance.hemoglobin),
    );

    let body_mesh = BakedMesh {
        name: "human_body".into(),
        positions: skin.positions,
        normals: skin.normals,
        tangents: skin.tangents,
        uvs: skin.uvs,
        indices: skin.indices,
        joint_indices: skin.joint_indices,
        joint_weights: skin.joint_weights,
        morph_targets,
        material: skin_material,
    };

    // 9. Build auxiliary anatomical submeshes with consistent morph filtering.
    let aux_meshes: Vec<BakedMesh> = pack
        .aux_submeshes
        .iter()
        .map(|aux| {
            build_aux_mesh(
                aux,
                pack,
                &deformed,
                &skeleton,
                morph_height_scale,
                filter_hero,
            )
        })
        .collect();

    Ok(GeneratedCharacter {
        spec: active_spec,
        deformed_canonical_positions: deformed,
        body_mesh,
        body_regions: skin.body_regions,
        body_region_ids: skin.body_region_ids,
        aux_meshes,
        eyes,
        skeleton,
        sockets,
        colliders,
        hidden_regions,
    })
}

/// The least a shape must move an auxiliary submesh to be kept on it, in metres.
const AUX_SHAPE_LEAST_M: f32 = 0.0005;

fn build_aux_mesh(
    aux: &AuxSubmeshTemplate,
    pack: &BodyPack,
    deformed: &[Vec3],
    skeleton: &FittedSkeleton,
    height_scale: f32,
    filter_hero: bool,
) -> BakedMesh {
    let cm = &pack.mesh;
    let fallback_bone = aux
        .default_bone
        .or_else(|| skeleton.find_role(&BoneRole::Head))
        .or_else(|| skeleton.find_any_bone(&["head", "neck_01"]))
        .unwrap_or(0);
    let has_split_uvs = !cm.uv_pool.is_empty() && aux.face_uvs.len() == aux.quads.len();

    let mut pair_to_new: HashMap<(u32, u32), u32> = HashMap::new();
    let mut new_to_canon: Vec<u32> = Vec::new();
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();
    let mut indices = Vec::with_capacity(aux.quads.len() * 6);

    let mut get_v = |old: u32, uv_idx: u32| -> u32 {
        let key = (old, uv_idx);
        if let Some(&n) = pair_to_new.get(&key) {
            return n;
        }
        let n = positions.len() as u32;
        pair_to_new.insert(key, n);
        new_to_canon.push(old);
        positions.push(deformed[old as usize]);
        uvs.push(if has_split_uvs {
            cm.uv_pool[uv_idx as usize]
        } else {
            cm.uvs[old as usize]
        });
        let w = cm.joint_weights[old as usize];
        let sum: f32 = w.iter().sum();
        if sum > 1e-4 {
            joint_indices.push(cm.joint_indices[old as usize]);
            joint_weights.push(normalize_weights(w));
        } else {
            joint_indices.push([fallback_bone, 0, 0, 0]);
            joint_weights.push([1.0, 0.0, 0.0, 0.0]);
        }
        n
    };

    for (fi, &q) in aux.quads.iter().enumerate() {
        let fq = if has_split_uvs {
            aux.face_uvs[fi]
        } else {
            [0; 4]
        };
        let a = get_v(q[0], fq[0]);
        let b = get_v(q[1], fq[1]);
        let c = get_v(q[2], fq[2]);
        indices.extend_from_slice(&[a, b, c]);
        if q[2] != q[3] {
            let d = get_v(q[3], fq[3]);
            indices.extend_from_slice(&[a, c, d]);
        }
    }

    if aux.recess_z.abs() > 1e-7 {
        for position in &mut positions {
            position.z -= aux.recess_z;
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);

    let morph_targets = match aux.morph_policy {
        AuxMorphPolicy::PackMatched => aux_shapes(
            pack,
            &new_to_canon,
            &positions,
            &normals,
            &indices,
            height_scale,
            filter_hero,
        ),
        AuxMorphPolicy::None => Vec::new(),
    };

    BakedMesh {
        name: aux.name.clone(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_targets,
        material: MaterialBinding::new(aux.material_key.clone(), aux.fallback),
    }
}

fn aux_shapes(
    pack: &BodyPack,
    new_to_canon: &[u32],
    positions: &[Vec3],
    normals: &[Vec3],
    indices: &[u32],
    height_scale: f32,
    filter_hero: bool,
) -> Vec<RuntimeMorphTarget> {
    // Map canonical vertex -> list of split render vertices in this aux mesh.
    let mut canon_to_new: HashMap<u32, Vec<usize>> = HashMap::with_capacity(new_to_canon.len());
    for (render_idx, &canon_idx) in new_to_canon.iter().enumerate() {
        canon_to_new.entry(canon_idx).or_default().push(render_idx);
    }

    let mut morph_targets = Vec::new();
    for morph in &pack.morphs {
        if morph.category == MorphCategory::Identity {
            continue;
        }
        if filter_hero && !HERO_CORE_ARKIT.contains(&morph.name.as_str()) {
            continue;
        }
        let mut position_deltas = vec![Vec3::ZERO; positions.len()];
        let mut most = 0.0_f32;
        for &delta in &morph.deltas {
            if let Some(targets) = canon_to_new.get(&delta.vertex) {
                let moved = morph.decode_delta(delta) * height_scale;
                most = most.max(moved.length());
                for &v in targets {
                    position_deltas[v] = moved;
                }
            }
        }
        if most < AUX_SHAPE_LEAST_M {
            continue;
        }
        let moved: Vec<Vec3> = positions
            .iter()
            .zip(&position_deltas)
            .map(|(&p, &d)| p + d)
            .collect();
        let normal_deltas = compute_smooth_normals(&moved, indices)
            .iter()
            .zip(normals)
            .map(|(&after, &before)| after - before)
            .collect();
        morph_targets.push(RuntimeMorphTarget {
            name: morph.name.clone(),
            position_deltas,
            normal_deltas,
        });
    }
    morph_targets
}

fn fit_eye(tpl: &EyeTemplate, deformed: &[Vec3]) -> EyeAnchor {
    let mut sum = Vec3::ZERO;
    let mut count = 0u32;
    for &v in &tpl.vertices {
        if let Some(&p) = deformed.get(v as usize) {
            sum += p;
            count += 1;
        }
    }
    let center = if count > 0 {
        sum / (count as f32)
    } else {
        Vec3::new(0.0, 1.6, 0.08)
    };
    let mut r_sum = 0.0_f32;
    for &v in &tpl.vertices {
        if let Some(&p) = deformed.get(v as usize) {
            r_sum += p.distance(center);
        }
    }
    let radius = if count > 0 {
        (r_sum / (count as f32)).clamp(0.008, 0.025)
    } else {
        0.0125
    };
    EyeAnchor {
        center,
        radius,
        bone: tpl.bone,
    }
}

/// Resolve pack-declared custom sliders, synthetic phenotype names, and
/// MakeHuman/ANNY multi-dimensional macro/face/figure targets.
#[allow(clippy::too_many_lines)]
fn resolve_identity_weights(pack: &BodyPack, spec: &CharacterSpec) -> BTreeMap<String, f32> {
    let mut map = BTreeMap::new();
    let p = &spec.phenotype;

    // 0. Pack-declared open-schema sliders (`pack.sliders` + `spec.sliders`).
    for slider in &pack.sliders {
        let raw = spec
            .sliders
            .get(slider.name.as_str())
            .copied()
            .unwrap_or(slider.default);
        if !raw.is_finite() {
            continue;
        }
        let val = raw.clamp(slider.min, slider.max);
        match &slider.rule {
            SliderRule::Direct { target, bias } => {
                let w = val + *bias;
                if w.abs() > 1e-5 {
                    *map.entry(target.clone()).or_insert(0.0) += w;
                }
            }
            SliderRule::Bipolar { pos, neg, bias } => {
                let w = val + *bias;
                if w > 1e-5 {
                    *map.entry(pos.clone()).or_insert(0.0) += w;
                } else if w < -1e-5 {
                    *map.entry(neg.clone()).or_insert(0.0) += -w;
                }
            }
        }
    }

    // 1. Simple synthetic names (preserved for synthetic-humanoid)
    map.insert("phenotype.weight".into(), p.weight.clamp(-1.0, 1.0));
    map.insert("phenotype.muscle".into(), p.muscle.clamp(-1.0, 1.0));
    map.insert("phenotype.sex".into(), p.sex.clamp(-1.0, 1.0));
    let age_norm = ((p.age - 28.0) / 57.0).clamp(-1.0, 1.0);
    map.insert("phenotype.age".into(), age_norm);
    map.insert(
        "phenotype.shoulder_width".into(),
        p.shoulder_width.clamp(-1.0, 1.0),
    );
    map.insert("phenotype.hip_width".into(), p.hip_width.clamp(-1.0, 1.0));

    // 2. MakeHuman / ANNY continuous macrodetails cube (only active if pack carries `macro.*`).
    let w_female = f32::midpoint(p.sex, 1.0).clamp(0.0, 1.0);
    let w_male = 1.0 - w_female;
    let (w_child, w_young, w_old) = if p.age <= 26.0 {
        let t = ((p.age - 12.0) / 14.0).clamp(0.0, 1.0);
        (1.0 - t, t, 0.0)
    } else {
        let t = ((p.age - 26.0) / 52.0).clamp(0.0, 1.0);
        (0.0, 1.0 - t, t)
    };
    let a_sum =
        (p.ancestry[0].max(0.0) + p.ancestry[1].max(0.0) + p.ancestry[2].max(0.0)).max(1e-5);
    let ancestries = [
        ("caucasian", p.ancestry[0].max(0.0) / a_sum),
        ("african", p.ancestry[1].max(0.0) / a_sum),
        ("asian", p.ancestry[2].max(0.0) / a_sum),
    ];
    let sexes = [("female", w_female), ("male", w_male)];
    let ages = [("child", w_child), ("young", w_young), ("old", w_old)];

    for (anc_name, wa) in ancestries {
        if wa <= 1e-4 {
            continue;
        }
        for (sex_name, ws) in sexes {
            if ws <= 1e-4 {
                continue;
            }
            for (age_name, wag) in ages {
                let w = wa * ws * wag;
                if w > 1e-4 {
                    map.insert(format!("macro.{anc_name}-{sex_name}-{age_name}"), w);
                }
            }
        }
    }

    let m = p.muscle.clamp(-1.0, 1.0);
    let (musc_lo, musc_mid, musc_hi) = if m < 0.0 {
        (-m, 1.0 + m, 0.0)
    } else {
        (0.0, 1.0 - m, m)
    };
    let wt = p.weight.clamp(-1.0, 1.0);
    let (mass_lo, mass_mid, mass_hi) = if wt < 0.0 {
        (-wt, 1.0 + wt, 0.0)
    } else {
        (0.0, 1.0 - wt, wt)
    };
    let muscles = [
        ("minmuscle", musc_lo),
        ("averagemuscle", musc_mid),
        ("maxmuscle", musc_hi),
    ];
    let weights_list = [
        ("minweight", mass_lo),
        ("averageweight", mass_mid),
        ("maxweight", mass_hi),
    ];

    for (sex_name, ws) in sexes {
        if ws <= 1e-4 {
            continue;
        }
        for (age_name, wag) in ages {
            if wag <= 1e-4 {
                continue;
            }
            for (m_name, wm) in muscles {
                if wm <= 1e-4 {
                    continue;
                }
                for (wt_name, ww) in weights_list {
                    let coeff = ws * wag * wm * ww;
                    if coeff > 1e-4 {
                        map.insert(
                            format!("macro.universal-{sex_name}-{age_name}-{m_name}-{wt_name}"),
                            coeff,
                        );
                    }
                }
            }
        }
    }

    for (control, value) in spec.body_sculpt.controls() {
        if value.is_finite() && value != 0. {
            map.insert(
                crate::figure::target_name(control, value),
                value.abs().min(1.),
            );
        }
    }

    // 3. Regional body & facial sculpt targets
    let mut push_pair = |val: f32, pos_name: &str, neg_name: &str| {
        let clamped = val.clamp(-1.5, 1.5);
        if clamped > 1e-4 {
            map.insert(pos_name.into(), clamped);
        } else if clamped < -1e-4 {
            map.insert(neg_name.into(), -clamped);
        }
    };

    push_pair(
        p.shoulder_width,
        "sculpt.torso_width_incr",
        "sculpt.torso_width_decr",
    );
    push_pair(
        p.hip_width,
        "sculpt.hip_width_incr",
        "sculpt.hip_width_decr",
    );

    let f = &spec.face;
    push_pair(f.chin_width, "face.chin_width_incr", "face.chin_width_decr");
    push_pair(
        f.cheek_height,
        "face.cheek_height_incr",
        "face.cheek_height_decr",
    );
    push_pair(f.cupids_bow, "face.cupids_bow_incr", "face.cupids_bow_decr");
    push_pair(f.face_width, "face.face_width_incr", "face.face_width_decr");
    push_pair(f.jaw_width, "face.jaw_width_incr", "face.jaw_width_decr");
    push_pair(
        f.chin_prominence,
        "face.chin_prom_incr",
        "face.chin_prom_decr",
    );
    push_pair(
        f.chin_height,
        "face.chin_height_incr",
        "face.chin_height_decr",
    );
    push_pair(f.cheekbones, "face.cheekbones_incr", "face.cheekbones_decr");
    push_pair(
        f.cheek_fullness,
        "face.cheek_full_incr",
        "face.cheek_full_decr",
    );
    push_pair(f.nose_width, "face.nose_width_incr", "face.nose_width_decr");
    push_pair(
        f.nose_length,
        "face.nose_length_incr",
        "face.nose_length_decr",
    );
    push_pair(
        f.nose_bridge,
        "face.nose_bridge_incr",
        "face.nose_bridge_decr",
    );
    push_pair(
        f.eye_size + NEUTRAL_EYE_SIZE,
        "face.eye_size_incr",
        "face.eye_size_decr",
    );
    push_pair(f.eye_tilt, "face.eye_tilt_incr", "face.eye_tilt_decr");
    push_pair(f.brow_ridge, "face.brow_ridge_incr", "face.brow_ridge_decr");
    push_pair(f.lip_fullness, "face.lip_full_incr", "face.lip_full_decr");
    push_pair(
        f.mouth_width,
        "face.mouth_width_incr",
        "face.mouth_width_decr",
    );

    // Explicit direct slider names in `spec.sliders` can also drive morphs directly
    // if no `SliderDef` claimed them.
    for (k, &v) in &spec.sliders {
        if v.is_finite() && !pack.sliders.iter().any(|s| s.name == *k) {
            map.insert(k.clone(), v.clamp(-2.0, 2.0));
        }
    }

    for (k, &v) in &spec.sculpt_overrides {
        if v.is_finite() {
            map.insert(k.clone(), v.clamp(-2.0, 2.0));
        }
    }
    map
}

fn apply_subtle_asymmetry(positions: &mut [Vec3], seed: u64, amount: f32) {
    let phase_a = ((seed & 0xFFFF) as f32) * 0.001;
    let phase_b = (((seed >> 16) & 0xFFFF) as f32) * 0.001;
    let amp = 0.0022 * amount.clamp(0.0, 1.0);
    for p in positions.iter_mut() {
        let side = p.x.signum();
        let wave = (p.y * 5.0 + phase_a).sin() * (p.z * 7.0 + phase_b).cos();
        p.x += wave * amp;
        p.y += side * wave * amp * 0.4;
    }
}

fn apply_height_policy(
    positions: &mut [Vec3],
    body_quads: &[[u32; 4]],
    policy: HeightPolicy,
    target_height_m: f32,
) -> f32 {
    if positions.is_empty() {
        return 1.0;
    }
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    if body_quads.is_empty() {
        for p in positions.iter() {
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
    } else {
        for q in body_quads {
            for &vi in q {
                if let Some(p) = positions.get(vi as usize) {
                    min_y = min_y.min(p.y);
                    max_y = max_y.max(p.y);
                }
            }
        }
    }
    if !min_y.is_finite() || !max_y.is_finite() {
        return 1.0;
    }
    match policy {
        HeightPolicy::Normalize { min_m, max_m } => {
            let current_height = (max_y - min_y).max(0.1);
            let scale = target_height_m.clamp(min_m, max_m) / current_height;
            for p in positions.iter_mut() {
                p.y -= min_y;
                *p *= scale;
            }
            scale
        }
        HeightPolicy::PreserveAuthored { ground_y } => {
            if ground_y {
                for p in positions.iter_mut() {
                    p.y -= min_y;
                }
            }
            1.0
        }
    }
}

fn fit_skeleton(pack: &BodyPack, deformed: &[Vec3]) -> Result<FittedSkeleton, EvalError> {
    let mut world_heads = Vec::with_capacity(pack.bones.len());
    let mut world_tails = Vec::with_capacity(pack.bones.len());
    let mut world_rots = Vec::with_capacity(pack.bones.len());
    for (idx, bone) in pack.bones.iter().enumerate() {
        if let Some(p) = bone.parent
            && usize::from(p) >= idx
        {
            return Err(EvalError::InvalidCanonicalMesh(format!(
                "bone {idx} ({}) has invalid or non-topological parent {p}",
                bone.name
            )));
        }
        world_heads.push(bone.head.evaluate(deformed));
        world_tails.push(bone.tail.evaluate(deformed));
        let rot = if bone.world_bind_rotation.is_finite()
            && bone.world_bind_rotation.length_squared() > 1e-6
        {
            bone.world_bind_rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        world_rots.push(rot);
    }

    let mut bones = Vec::with_capacity(pack.bones.len());
    for (idx, tpl) in pack.bones.iter().enumerate() {
        let world_pos = world_heads[idx];
        let world_tail = world_tails[idx];
        let world_rot = world_rots[idx];
        let (local_translation, local_rotation) = match tpl.parent {
            Some(p) => {
                let p_idx = usize::from(p);
                let inv_parent = world_rots[p_idx].inverse();
                (
                    inv_parent * (world_pos - world_heads[p_idx]),
                    (inv_parent * world_rot).normalize(),
                )
            }
            None => (world_pos, world_rot),
        };
        let inverse_bind_matrix = Mat4::from_rotation_translation(world_rot, world_pos).inverse();
        bones.push(FittedBone {
            name: tpl.name.clone(),
            parent: tpl.parent,
            world_position: world_pos,
            world_tail,
            world_rotation: world_rot,
            local_translation,
            local_rotation,
            inverse_bind_matrix,
            role: tpl.role.clone(),
            twist: tpl.twist,
        });
    }
    Ok(FittedSkeleton { bones })
}

fn fit_sockets(pack: &BodyPack, deformed: &[Vec3], skeleton: &FittedSkeleton) -> SocketTable {
    let mut sockets = BTreeMap::new();
    let mut named = BTreeMap::new();
    for tpl in &pack.sockets {
        let Some(parent_bone) = skeleton.bones.get(tpl.parent_bone as usize) else {
            continue;
        };
        let origin = tpl.origin.evaluate(deformed);
        let fwd_target = tpl.frame.forward_target.evaluate(deformed);
        let fwd_raw = fwd_target - origin;
        let z_axis = if fwd_raw.length_squared() > 1e-8 {
            fwd_raw.normalize()
        } else {
            Vec3::Z
        };
        let up_hint = if tpl.frame.up_hint.length_squared() > 1e-8 {
            tpl.frame.up_hint.normalize()
        } else {
            Vec3::Y
        };
        let x_raw = up_hint.cross(z_axis);
        let x_axis = if x_raw.length_squared() > 1e-8 {
            x_raw.normalize()
        } else {
            let fallback_up = if z_axis.x.abs() < 0.9 {
                Vec3::X
            } else {
                Vec3::Y
            };
            fallback_up.cross(z_axis).normalize()
        };
        let y_axis = z_axis.cross(x_axis).normalize();
        let world_rot = Quat::from_mat3(&Mat3::from_cols(x_axis, y_axis, z_axis)).normalize();

        let inv_parent = parent_bone.world_rotation.inverse();
        let local_translation = inv_parent * (origin - parent_bone.world_position);
        let local_rotation = (inv_parent * world_rot).normalize();

        let solved = SolvedSocket {
            name: tpl.name.clone(),
            id: tpl.id,
            parent_bone: tpl.parent_bone,
            world_translation: origin,
            world_rotation: world_rot,
            local_translation,
            local_rotation,
        };
        if let Some(id) = tpl.id {
            sockets.insert(id, solved.clone());
        }
        named.insert(tpl.name.clone(), solved);
    }
    SocketTable { sockets, named }
}

fn fit_colliders(
    pack: &BodyPack,
    deformed: &[Vec3],
    skeleton: &FittedSkeleton,
) -> Vec<BodyCollider> {
    let mut out = Vec::with_capacity(pack.colliders.len());
    for tpl in &pack.colliders {
        let Some(bone) = skeleton.bones.get(tpl.bone as usize) else {
            continue;
        };
        let start = bone.world_position;
        let end = bone.world_tail;
        let seg = end - start;
        let seg_len_sq = seg.length_squared().max(1e-6);

        let mut radius_sum = 0.0_f32;
        let mut count = 0u32;
        for &v in &tpl.sample_vertices {
            if let Some(&p) = deformed.get(v as usize) {
                let t = ((p - start).dot(seg) / seg_len_sq).clamp(0.0, 1.0);
                let closest = start + seg * t;
                radius_sum += p.distance(closest);
                count += 1;
            }
        }
        let radius = if count > 0 {
            (radius_sum / count as f32).max(0.02)
        } else {
            0.05
        };

        out.push(BodyCollider {
            name: tpl.name.clone(),
            bone: tpl.bone,
            start,
            end,
            radius,
        });
    }
    out
}

/// Normalize 4 skinning weights so their sum is exactly `1.0`.
pub fn normalize_weights(w: [f32; 4]) -> [f32; 4] {
    let clamped = [w[0].max(0.0), w[1].max(0.0), w[2].max(0.0), w[3].max(0.0)];
    let sum = clamped[0] + clamped[1] + clamped[2] + clamped[3];
    if sum > 1e-6 {
        [
            clamped[0] / sum,
            clamped[1] / sum,
            clamped[2] / sum,
            clamped[3] / sum,
        ]
    } else {
        [1.0, 0.0, 0.0, 0.0]
    }
}

/// Compute smooth area-weighted vertex normals for an indexed triangle mesh.
pub fn compute_smooth_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut accum = vec![Vec3::ZERO; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let p0 = positions[i0];
        let p1 = positions[i1];
        let p2 = positions[i2];
        let fn_area = (p1 - p0).cross(p2 - p0);
        accum[i0] += fn_area;
        accum[i1] += fn_area;
        accum[i2] += fn_area;
    }
    accum
        .into_iter()
        .map(|n| {
            if n.length_squared() > 1e-12 {
                n.normalize()
            } else {
                Vec3::Y
            }
        })
        .collect()
}

/// UV distance covered per metre along the edge between two corners.
fn uv_density(a: (Vec3, Vec2), b: (Vec3, Vec2)) -> f32 {
    a.1.distance(b.1) / a.0.distance(b.0).max(1e-6)
}

/// The most texture an edge may cover per metre before it counts as crossing a seam.
#[must_use]
pub fn seam_density_bound(positions: &[Vec3], uvs: &[Vec2], indices: &[u32]) -> f32 {
    let mut densities: Vec<f32> = indices
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|tri| {
            let corner = |slot: usize| (positions[tri[slot] as usize], uvs[tri[slot] as usize]);
            [
                uv_density(corner(0), corner(1)),
                uv_density(corner(1), corner(2)),
                uv_density(corner(2), corner(0)),
            ]
        })
        .collect();
    if densities.is_empty() {
        return f32::INFINITY;
    }
    let rank = densities.len() * 9 / 10;
    let (_, percentile, _) = densities.select_nth_unstable_by(rank, f32::total_cmp);
    *percentile * 3.0
}

/// Whether a face covers more than `max_density` of UV per metre along any edge.
#[must_use]
pub fn crosses_uv_seam(corners: [(Vec3, Vec2); 3], max_density: f32) -> bool {
    (0..3).any(|i| uv_density(corners[i], corners[(i + 1) % 3]) > max_density)
}

/// Legacy v2 seam-vertex detector (only invoked on legacy v2 packs lacking `face_uvs`).
fn seam_vertices(positions: &[Vec3], uvs: &[Vec2], indices: &[u32], max_density: f32) -> Vec<bool> {
    let mut edges = vec![(0u32, 0u32); positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        for slot in 0..3 {
            let (a, b) = (tri[slot] as usize, tri[(slot + 1) % 3] as usize);
            let over = uv_density((positions[a], uvs[a]), (positions[b], uvs[b])) > max_density;
            for vertex in [a, b] {
                edges[vertex].0 += u32::from(over);
                edges[vertex].1 += 1;
            }
        }
    }
    edges.iter().map(|&(over, all)| over * 2 > all).collect()
}

/// Legacy v2 seam repair for packs that stored only 1 UV per vertex.
fn seam_repair(
    corners: [(Vec3, Vec2); 3],
    stray: [bool; 3],
    max_density: f32,
) -> Option<[Option<Vec2>; 3]> {
    if !crosses_uv_seam(corners, max_density) {
        return None;
    }
    let mut moved = [None; 3];
    let placed: Vec<usize> = (0..3).filter(|&slot| !stray[slot]).collect();
    match placed[..] {
        [only] => {
            for slot in (0..3).filter(|&slot| slot != only) {
                moved[slot] = Some(corners[only].1);
            }
        }
        [first, second] => {
            let apart = uv_density(corners[first], corners[second]) > max_density;
            let anchor = if apart {
                corners[first].1
            } else {
                (corners[first].1 + corners[second].1) * 0.5
            };
            moved[3 - first - second] = Some(anchor);
            if apart {
                moved[second] = Some(anchor);
            }
        }
        _ => {
            let densities = [0, 1, 2].map(|i| uv_density(corners[i], corners[(i + 1) % 3]));
            let sound = densities
                .iter()
                .enumerate()
                .filter(|(_, density)| **density <= max_density)
                .min_by(|a, b| a.1.total_cmp(b.1));
            if let Some((edge, _)) = sound {
                moved[(edge + 2) % 3] = Some((corners[edge].1 + corners[(edge + 1) % 3].1) * 0.5);
            } else {
                moved[1] = Some(corners[0].1);
                moved[2] = Some(corners[0].1);
            }
        }
    }
    Some(moved)
}

/// Compute `MikkTSpace` tangents matching Bevy's own `Mesh::generate_tangents` convention.
pub fn compute_mikktspace_tangents(
    positions: &[Vec3],
    normals: &[Vec3],
    uvs: &[Vec2],
    indices: &[u32],
) -> Vec<Vec4> {
    struct MikkMesh<'a> {
        positions: &'a [Vec3],
        normals: &'a [Vec3],
        uvs: &'a [Vec2],
        indices: &'a [u32],
        tangents: Vec<Vec4>,
    }

    impl bevy_mikktspace::Geometry for MikkMesh<'_> {
        fn num_faces(&self) -> usize {
            self.indices.len() / 3
        }

        fn num_vertices_of_face(&self, _face: usize) -> usize {
            3
        }

        fn position(&self, face: usize, vert: usize) -> [f32; 3] {
            self.positions[self.indices[face * 3 + vert] as usize].to_array()
        }

        fn normal(&self, face: usize, vert: usize) -> [f32; 3] {
            self.normals[self.indices[face * 3 + vert] as usize].to_array()
        }

        fn tex_coord(&self, face: usize, vert: usize) -> [f32; 2] {
            self.uvs[self.indices[face * 3 + vert] as usize].to_array()
        }

        fn set_tangent(
            &mut self,
            tangent_space: Option<bevy_mikktspace::TangentSpace>,
            face: usize,
            vert: usize,
        ) {
            if let Some(ts) = tangent_space {
                let tangent = ts.tangent_encoded();
                let idx = self.indices[face * 3 + vert] as usize;
                if tangent.iter().all(|c| c.is_finite()) {
                    self.tangents[idx] = Vec4::from_array(tangent);
                }
            }
        }
    }

    let mut helper = MikkMesh {
        positions,
        normals,
        uvs,
        indices,
        tangents: vec![Vec4::new(1.0, 0.0, 0.0, 1.0); positions.len()],
    };
    let _ = bevy_mikktspace::generate_tangents(&mut helper);
    for (t, &n) in helper.tangents.iter_mut().zip(normals) {
        let xyz = Vec3::new(t.x, t.y, t.z);
        let along_normal = xyz.normalize_or_zero().dot(n).abs() > 0.9;
        if xyz.length_squared() < 1e-6 || !xyz.is_finite() || along_normal {
            let fallback = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
            let ortho = fallback.cross(n).normalize_or(Vec3::X);
            *t = Vec4::new(ortho.x, ortho.y, ortho.z, 1.0);
        }
    }
    helper.tangents
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face_with_third_corner_at(stray_uv: Vec2) -> [(Vec3, Vec2); 3] {
        [
            (Vec3::ZERO, Vec2::new(0.5, 0.5)),
            (Vec3::new(0.005, 0.0, 0.0), Vec2::new(0.505, 0.5)),
            (Vec3::new(0.0, 0.005, 0.0), stray_uv),
        ]
    }

    const PLACED: [bool; 3] = [false; 3];

    #[test]
    fn a_corner_on_another_island_moves_onto_the_sound_edge() {
        let corners = face_with_third_corner_at(Vec2::new(0.6, 0.5));
        let moved = seam_repair(corners, PLACED, 3.0);
        assert_eq!(moved, Some([None, None, Some(Vec2::new(0.5025, 0.5))]));
    }

    #[test]
    fn a_face_with_no_sound_edge_collapses_onto_its_first_corner() {
        let mut corners = face_with_third_corner_at(Vec2::new(0.6, 0.5));
        corners[1].1 = Vec2::new(0.7, 0.2);
        let moved = seam_repair(corners, PLACED, 3.0);
        let first = Some(Vec2::new(0.5, 0.5));
        assert_eq!(moved, Some([None, first, first]));
    }

    #[test]
    fn seam_corners_take_the_uv_of_the_one_placed_corner() {
        let corners = face_with_third_corner_at(Vec2::new(0.6, 0.5));
        let moved = seam_repair(corners, [true, true, false], 3.0);
        let placed = Some(Vec2::new(0.6, 0.5));
        assert_eq!(moved, Some([placed, placed, None]));
    }

    #[test]
    fn a_seam_corner_moves_between_two_placed_corners() {
        let corners = face_with_third_corner_at(Vec2::new(0.6, 0.5));
        let moved = seam_repair(corners, [false, false, true], 3.0);
        assert_eq!(moved, Some([None, None, Some(Vec2::new(0.5025, 0.5))]));
    }

    #[test]
    fn an_evenly_mapped_face_is_left_alone() {
        let corners = face_with_third_corner_at(Vec2::new(0.5, 0.505));
        assert_eq!(seam_repair(corners, PLACED, 3.0), None);
    }

    #[test]
    fn a_vertex_with_mostly_stretched_edges_is_on_a_seam() {
        let ring = [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y];
        let mut positions = vec![Vec3::ZERO];
        let mut uvs = vec![Vec2::new(0.9, 0.9)];
        for offset in ring {
            positions.push(offset.extend(0.0) * 0.01);
            uvs.push(Vec2::splat(0.5) + offset * 0.01);
        }
        let indices = [0, 1, 2, 0, 2, 3, 0, 3, 4, 0, 4, 1];
        let on_seam = seam_vertices(&positions, &uvs, &indices, 3.0);
        assert_eq!(on_seam, [true, false, false, false, false]);
    }

    #[test]
    fn the_density_bound_ignores_a_few_seam_faces() {
        let mut positions = Vec::new();
        let mut uvs = Vec::new();
        for _ in 0..20 {
            positions.extend([Vec3::ZERO, Vec3::X * 0.01, Vec3::Y * 0.01]);
            uvs.extend([Vec2::ZERO, Vec2::X * 0.01, Vec2::Y * 0.01]);
        }
        positions.extend([Vec3::ZERO, Vec3::X * 0.01, Vec3::Y * 0.01]);
        uvs.extend([Vec2::ZERO, Vec2::X * 0.01, Vec2::new(0.9, 0.9)]);
        let indices: Vec<u32> = (0..positions.len() as u32).collect();
        let bound = seam_density_bound(&positions, &uvs, &indices);
        assert!((bound - 3.0).abs() < 0.01, "bound was {bound}");
    }

    #[test]
    fn collapsed_uvs_still_get_a_tangent_across_the_surface() {
        let positions = [Vec3::ZERO, Vec3::Y, Vec3::Z];
        let normals = [Vec3::X; 3];
        let uvs = [Vec2::splat(0.5); 3];
        let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &[0, 1, 2]);
        for tangent in tangents {
            let along_normal = tangent.truncate().dot(Vec3::X).abs();
            assert!(
                along_normal < 0.1,
                "tangent {tangent} lies along the normal"
            );
            assert!((tangent.truncate().length() - 1.0).abs() < 1e-3);
        }
    }

    fn canonical_pack() -> Option<BodyPack> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/people/canonical.bodypack");
        match std::fs::read(path) {
            Ok(bytes) => Some(crate::decode_body_pack(&bytes).expect("the pack decodes")),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => panic!("reading the pack: {err}"),
        }
    }

    fn moved_by(mesh: &BakedMesh, shape: &str) -> Vec<Vec3> {
        mesh.morph_targets
            .iter()
            .find(|target| target.name == shape)
            .map_or_else(
                || vec![Vec3::ZERO; mesh.positions.len()],
                |target| target.position_deltas.clone(),
            )
    }

    #[test]
    fn the_lower_teeth_and_the_tongue_drop_with_the_jaw_and_the_upper_teeth_stay() {
        let Some(pack) = canonical_pack() else {
            return;
        };
        let body = CharacterSpec::default();
        let mut head = CharacterSpec::random(23);
        head.phenotype.sex = -0.8;
        for character in [
            generate_character(&pack, &body, BodyRegionMask::NONE).expect("bakes"),
            generate_character_with_head(&pack, &body, &head, BodyRegionMask::NONE).expect("bakes"),
        ] {
            let skin = &character.body_mesh;
            let skin_jaw = moved_by(skin, "jawOpen");
            let nearest_skin = |p: Vec3| {
                (0..skin.positions.len())
                    .min_by(|&a, &b| {
                        skin.positions[a]
                            .distance_squared(p)
                            .total_cmp(&skin.positions[b].distance_squared(p))
                    })
                    .expect("the skin has vertices")
            };
            for part in &character.aux_meshes {
                let jaw = moved_by(part, "jawOpen");
                let (moved, still): (Vec<usize>, Vec<usize>) =
                    (0..jaw.len()).partition(|&v| jaw[v].length() > 1e-4);
                if part.name.contains("teeth") {
                    assert!(
                        moved.len() * 3 > jaw.len() && still.len() * 3 > jaw.len(),
                        "{}: {} of {} move",
                        part.name,
                        moved.len(),
                        jaw.len()
                    );
                    let height = |row: &[usize]| {
                        row.iter().map(|&v| part.positions[v].y).sum::<f32>() / row.len() as f32
                    };
                    assert!(
                        height(&moved) + 0.005 < height(&still),
                        "the teeth that move are the lower row"
                    );
                } else {
                    assert_eq!(still.len(), 0, "the whole tongue moves with the jaw");
                }
                let mut ratios: Vec<f32> = moved
                    .iter()
                    .map(|&v| {
                        let near = skin_jaw[nearest_skin(part.positions[v])].length();
                        jaw[v].length() / near.max(1e-4)
                    })
                    .collect();
                ratios.sort_by(f32::total_cmp);
                let ratio = ratios[ratios.len() / 2];
                assert!(
                    (0.6..=1.6).contains(&ratio),
                    "{} moves {ratio:.2} times what the skin nearest it does",
                    part.name
                );
                let down = moved.iter().map(|&v| jaw[v].y).sum::<f32>() / moved.len() as f32;
                assert!(down < -0.005, "{} drops {down} m", part.name);
            }
        }
    }

    #[test]
    fn a_shape_turns_the_normals_of_a_vertex_cut_off_a_seam_as_it_turns_its_twin() {
        let Some(pack) = canonical_pack() else {
            return;
        };
        let character = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("bakes");
        let skin = &character.body_mesh;
        let mut twins: std::collections::HashMap<[u32; 3], Vec<usize>> =
            std::collections::HashMap::new();
        for (vertex, position) in skin.positions.iter().enumerate() {
            twins
                .entry(position.to_array().map(f32::to_bits))
                .or_default()
                .push(vertex);
        }
        let cut: Vec<&Vec<usize>> = twins.values().filter(|twins| twins.len() > 1).collect();
        assert!(cut.len() > 50, "the skin is cut along its seams");
        for target in &skin.morph_targets {
            for twins in &cut {
                for &a in *twins {
                    let gap = (target.normal_deltas[a] - target.normal_deltas[twins[0]]).length();
                    assert!(gap < 1e-5, "{} turns two twins {gap} apart", target.name);
                }
            }
        }
        let blink = skin
            .morph_targets
            .iter()
            .find(|target| target.name == "eyeBlinkLeft")
            .expect("the pack blinks");
        let eyes = character.eyes.expect("the pack has eyes")[0].center.y;
        for (vertex, position) in skin.positions.iter().enumerate() {
            if position.y < eyes - 0.06 {
                let turned = blink.normal_deltas[vertex].length();
                assert!(
                    turned < 1e-5,
                    "a blink turns a normal at {position} by {turned}"
                );
            }
        }
    }

    #[test]
    fn hero_rig_adds_twist_jaw_and_eye_bones_on_canonical_pack() {
        let Some(pack) = canonical_pack() else {
            return;
        };
        let spec = CharacterSpec {
            rig: RigProfile::HeroRig,
            ..Default::default()
        };
        let ch = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("hero rig bakes");
        assert!(ch.skeleton.find_role(&BoneRole::Jaw).is_some());
        assert!(ch.skeleton.find_role(&BoneRole::EyeLeft).is_some());
        assert!(ch.skeleton.find_role(&BoneRole::EyeRight).is_some());
        let twist_count = ch
            .skeleton
            .bones
            .iter()
            .filter(|b| b.role == Some(BoneRole::Twist))
            .count();
        assert_eq!(twist_count, 8, "expected 8 limb twist bones");
        // Verify twist weights actually transferred onto the mesh.
        let has_twist_weight = ch
            .body_mesh
            .joint_indices
            .iter()
            .zip(&ch.body_mesh.joint_weights)
            .any(|(ji, jw)| {
                ji.iter().zip(jw).any(|(&j, &w)| {
                    w > 0.01 && ch.skeleton.bones[usize::from(j)].role == Some(BoneRole::Twist)
                })
            });
        assert!(
            has_twist_weight,
            "expected vertices weighted to twist bones"
        );
    }

    #[test]
    fn head_swap_preserves_body_normals_and_tangents_on_lod0_hero() {
        let pack = crate::build_synthetic_pack();
        let body = CharacterSpec {
            lod: LodLevel::Lod0Hero,
            ..Default::default()
        };
        let mut head = CharacterSpec::random(42);
        head.lod = LodLevel::Lod0Hero;
        let plain = generate_character(&pack, &body, BodyRegionMask::NONE).expect("plain lod0");
        let swapped = generate_character_with_head(&pack, &body, &head, BodyRegionMask::NONE)
            .expect("swap lod0");
        assert_eq!(
            plain.body_mesh.positions.len(),
            swapped.body_mesh.positions.len()
        );
        // Lower-body vertices must have identical normals and tangents.
        let mut checked = 0usize;
        for i in 0..plain.body_mesh.positions.len() {
            if plain.body_mesh.positions[i].y < 1.2 {
                assert_eq!(plain.body_mesh.normals[i], swapped.body_mesh.normals[i]);
                assert_eq!(plain.body_mesh.tangents[i], swapped.body_mesh.tangents[i]);
                checked += 1;
            }
        }
        assert!(checked > 100);
    }
}
