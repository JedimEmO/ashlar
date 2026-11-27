//! CPU character baking pipeline: morph evaluation, Catmull-Clark LOD0
//! subdivision, landmark skeleton fitting, eye/mouth extraction, socket &
//! collider solving, `BodyRegionMask` culling, and `MikkTSpace` tangents.

use std::collections::BTreeMap;

use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use thiserror::Error;

use crate::{
    MAX_JOINTS, MAX_MORPH_TARGETS,
    mask::{BodyRegion, BodyRegionMask},
    material::{MaterialBinding, MaterialParam, PbrFallback},
    pack::{AuxSubmeshTemplate, BodyPack, EyeTemplate, MorphCategory, SocketId},
    spec::{CharacterSpec, LodLevel},
    subdiv::{MorphSource, subdivide_catmull_clark},
};

/// Errors produced during character evaluation.
#[derive(Debug, Error)]
pub enum EvalError {
    /// An outfit references a recipe missing from its registry.
    #[error("no equipment recipe {key:?} registered for slot {slot}")]
    UnknownEquipmentRecipe {
        /// Wardrobe slot requesting the recipe.
        slot: String,
        /// Missing registry key.
        key: String,
    },
    /// Pack exceeded Bevy's hard-coded `MAX_JOINTS` limit.
    #[error("skeleton has {0} bones, exceeding MAX_JOINTS ({MAX_JOINTS})")]
    TooManyBones(usize),
    /// Active runtime morph targets exceeded Bevy's `MAX_MORPH_TARGETS` limit.
    #[error(
        "character has {0} runtime morph targets, exceeding MAX_MORPH_TARGETS ({MAX_MORPH_TARGETS})"
    )]
    TooManyMorphTargets(usize),
    /// Canonical mesh had mismatched attribute array lengths.
    #[error("canonical mesh attribute mismatch: {0}")]
    InvalidCanonicalMesh(String),
}

/// Baked triangle mesh ready for Bevy upload or glTF export.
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
    /// Standardized `ARKit` / corrective target name.
    pub name: String,
    /// Position delta per mesh vertex.
    pub position_deltas: Vec<Vec3>,
    /// Normal delta per mesh vertex.
    pub normal_deltas: Vec<Vec3>,
}

/// One auto-fitted bone in the character's rest skeleton.
#[derive(Clone, Debug)]
pub struct FittedBone {
    /// Standardized bone name.
    pub name: String,
    /// Parent bone index (`None` for root).
    pub parent: Option<u16>,
    /// World-space rest position (joint pivot).
    pub world_position: Vec3,
    /// World-space tail position (for bone length and collider alignment).
    pub world_tail: Vec3,
    /// Rest-pose translation relative to parent bone.
    pub local_translation: Vec3,
    /// Rest-pose rotation relative to parent bone (identity in bind pose).
    pub local_rotation: Quat,
    /// Inverse bind matrix (`Mat4::from_translation(-world_position)` for identity bind orientation).
    pub inverse_bind_matrix: Mat4,
}

/// Complete auto-fitted humanoid skeleton.
#[derive(Clone, Debug)]
pub struct FittedSkeleton {
    /// Bones in topological parent-before-child order.
    pub bones: Vec<FittedBone>,
}

impl FittedSkeleton {
    /// Look up a bone index by canonical name.
    pub fn find_bone(&self, name: &str) -> Option<u16> {
        self.bones
            .iter()
            .position(|b| b.name == name)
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

/// Solved transform for one canonical equipment attachment socket.
#[derive(Clone, Copy, Debug)]
pub struct SolvedSocket {
    /// Canonical socket identifier.
    pub id: SocketId,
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
    /// Sockets indexed by [`SocketId`].
    pub sockets: BTreeMap<SocketId, SolvedSocket>,
}

impl SocketTable {
    /// Retrieve a solved socket by ID.
    pub fn get(&self, id: SocketId) -> Option<&SolvedSocket> {
        self.sockets.get(&id)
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
    /// Parent skeleton bone index (`head`).
    pub bone: u16,
}

/// Output of baking a [`CharacterSpec`] against an [`BodyPack`].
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
    /// Auxiliary anatomical meshes (e.g. teeth, tongue) deformed with the body.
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
/// so the GPU morph storage slab stays (~52 MiB) well under wgpu's 128 MiB binding limit.
const HERO_CORE_ARKIT: &[&str] = &[
    "jawOpen",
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
    "browInnerUp",
    "browDownLeft",
    "browDownRight",
    "cheekPuff",
    "cheekSquintLeft",
    "cheekSquintRight",
    "noseSneerLeft",
    "noseSneerRight",
];

/// How far the teeth are set back from where the pack places them, in metres.
const TEETH_RECESS_M: f32 = 0.002;

/// Share of `face.eye_size_incr` applied when `FaceSculptSpec::eye_size` is 0.
const NEUTRAL_EYE_SIZE: f32 = 0.3;

/// How far up the neck past the first ring of vertices from where it meets the shoulders,
/// in metres, another person's head leaves the body's neck as it is, so the edge and the
/// normals along it are the body's.
const NECK_HELD_M: f32 = 0.015;

/// How far up the neck another person's head has its own shape whole: about the line of
/// the jaw at the front and the base of the skull behind.
const NECK_FREE_M: f32 = 0.07;

/// Bake a [`CharacterSpec`] against `pack`, culling faces matching `hidden_regions`.
pub fn generate_character(
    pack: &BodyPack,
    spec: &CharacterSpec,
    hidden_regions: BodyRegionMask,
) -> Result<GeneratedCharacter, EvalError> {
    generate(pack, spec, None, hidden_regions)
}

/// Bake the body `body` describes with the head of the person `head` describes on it.
///
/// The head and the neck, [`BodyRegionMask::HEAD_AND_NECK`], are the shape `head` gives
/// them at the body's height, with the teeth, the tongue and the eyes in it, set where the
/// body's head is. Down the neck that shape gives way to the body's, which it is wholly
/// where the neck meets the shoulders: the vertices there, and the normals and tangents
/// of the skin along that edge, are the body's own. The rest of the body, the skeleton,
/// the sockets and the colliders are what [`generate_character`] makes of `body`, so
/// anything cut for that body fits.
///
/// The result's `spec` is `head`'s, at the body's height and with its rig and detail,
/// so the maps made from it are the head's person's.
///
/// # Errors
///
/// As [`generate_character`].
pub fn generate_character_with_head(
    pack: &BodyPack,
    body: &CharacterSpec,
    head: &CharacterSpec,
    hidden_regions: BodyRegionMask,
) -> Result<GeneratedCharacter, EvalError> {
    generate(pack, body, Some(head), hidden_regions)
}

/// The rest positions `spec` gives the pack's vertices, standing on the ground at its
/// height, and the scale that height took.
fn deform(pack: &BodyPack, spec: &CharacterSpec) -> (Vec<Vec3>, f32) {
    let cm = &pack.mesh;
    // 1. Evaluate identity morphs (plus explicit resting sculpt_overrides) into deformed positions.
    let mut deformed = cm.positions.clone();
    let weights = resolve_identity_weights(spec);
    for morph in &pack.morphs {
        let is_override = spec.sculpt_overrides.contains_key(morph.name.as_str());
        if morph.category != MorphCategory::Identity && !is_override {
            continue;
        }
        if let Some(&w) = weights.get(morph.name.as_str())
            && w.abs() > 1e-5
        {
            for &delta in &morph.deltas {
                if let Some(pos) = deformed.get_mut(delta.vertex as usize) {
                    *pos += morph.decode_delta(delta) * w;
                }
            }
        }
    }

    // 2. Apply subtle deterministic anatomical asymmetry.
    if spec.phenotype.asymmetry > 1e-4 {
        apply_subtle_asymmetry(&mut deformed, spec.seed, spec.phenotype.asymmetry);
    }

    // 3. Scale cleanly to target standing height (measured on body vertices) and ground at y = 0.
    let height_scale =
        normalize_height_and_ground(&mut deformed, &cm.quads, spec.phenotype.height_m);

    crate::figure::fit_missing_targets(pack, spec, &mut deformed);
    (deformed, height_scale)
}

/// Puts the head and neck `theirs` gives the pack's vertices onto `deformed`, with their
/// head where `deformed` has its own, giving way down the neck to `deformed` as it is.
/// Returns how much of each vertex is the head's, as [`head_reach`] has it.
fn put_head(pack: &BodyPack, deformed: &mut [Vec3], theirs: &CharacterSpec) -> Vec<f32> {
    let (shape, _) = deform(pack, theirs);
    let shift = pack
        .bones
        .iter()
        .find(|bone| bone.name == "head")
        .map_or(Vec3::ZERO, |bone| {
            bone.head.evaluate(&shape) - bone.head.evaluate(deformed)
        });
    let reach = head_reach(pack, deformed);
    for ((position, theirs), reach) in deformed.iter_mut().zip(&shape).zip(&reach) {
        if *reach > 0.0 {
            *position += (*theirs - shift - *position) * *reach;
        }
    }
    reach
}

/// How much each of the pack's vertices is the head's: 0 on the body, along the edge where
/// the neck meets it and on the ring next to that, rising to 1 by [`NECK_FREE_M`] up the
/// neck, measured over the skin. A vertex on no face of the skin, a tooth or an eye, is
/// as much the head's as the nearest that is.
fn head_reach(pack: &BodyPack, positions: &[Vec3]) -> Vec<f32> {
    use std::{cmp::Reverse, collections::BinaryHeap};

    let cm = &pack.mesh;
    let count = positions.len();
    let mut in_head = vec![false; count];
    let mut on_body = vec![false; count];
    let mut edges: Vec<Vec<u32>> = vec![Vec::new(); count];
    for (quad, region) in cm.quads.iter().zip(&cm.face_regions) {
        let head = BodyRegionMask::HEAD_AND_NECK.contains(*region);
        let corners: &[u32] = if quad[2] == quad[3] {
            &quad[..3]
        } else {
            &quad[..]
        };
        for (at, &vertex) in corners.iter().enumerate() {
            let Some(slot) = in_head.get_mut(vertex as usize) else {
                continue;
            };
            if head {
                *slot = true;
                let next = corners[(at + 1) % corners.len()];
                if (next as usize) < count {
                    edges[vertex as usize].push(next);
                    edges[next as usize].push(vertex);
                }
            } else {
                on_body[vertex as usize] = true;
            }
        }
    }

    // Distances over the head's skin from the edge it shares with the body and the ring of
    // vertices next to it, which stay where they are: the normals along the edge are
    // made of the faces on either side of it.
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
            let t =
                ((distance[vertex] - NECK_HELD_M) / (NECK_FREE_M - NECK_HELD_M)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        })
        .collect();

    // The teeth, the tongue and the eyes follow the skin nearest them.
    let skin: Vec<usize> = (0..count)
        .filter(|&vertex| in_head[vertex] || on_body[vertex])
        .collect();
    for vertex in 0..count {
        if in_head[vertex] || on_body[vertex] {
            continue;
        }
        let here = positions[vertex];
        if let Some(&nearest) = skin.iter().min_by(|&&a, &&b| {
            positions[a]
                .distance_squared(here)
                .total_cmp(&positions[b].distance_squared(here))
        }) {
            reach[vertex] = reach[nearest];
        }
    }
    reach
}

#[allow(clippy::too_many_lines)]
fn generate(
    pack: &BodyPack,
    spec: &CharacterSpec,
    head: Option<&CharacterSpec>,
    hidden_regions: BodyRegionMask,
) -> Result<GeneratedCharacter, EvalError> {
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

    // 1 to 3. Identity morphs, asymmetry, height and the figure's own fit.
    let (mut deformed, height_scale) = deform(pack, spec);

    // 4. Solve landmark-driven skeleton, sockets, colliders, and eye anchors. The skeleton
    //    is the body's, whoever's head it carries; the eyes are where the head has them.
    let skeleton = fit_skeleton(pack, &deformed);
    let sockets = fit_sockets(pack, &deformed, &skeleton);
    let colliders = fit_colliders(pack, &deformed, &skeleton);
    // With another's head, the body as it is and how much of each vertex is the head's.
    let mut kept = None;
    let spec = &match head {
        Some(head) if head != spec => {
            let mut theirs = head.clone();
            theirs.phenotype.height_m = spec.phenotype.height_m;
            theirs.rig = spec.rig;
            theirs.lod = spec.lod;
            let reach = put_head(pack, &mut deformed, &theirs);
            kept = Some((reach, generate(pack, spec, None, hidden_regions)?));
            theirs
        }
        _ => spec.clone(),
    };
    let eyes = pack
        .eyes
        .as_ref()
        .map(|[l, r]| [fit_eye(l, &deformed), fit_eye(r, &deformed)]);

    // 5. Optional Catmull-Clark 1-level subdivision for Lod0Hero on surviving (unculled) quads.
    let mut surviving_quads = Vec::with_capacity(cm.quads.len());
    let mut surviving_regions = Vec::with_capacity(cm.quads.len());
    for (&q, &r) in cm.quads.iter().zip(&cm.face_regions) {
        if !hidden_regions.contains(r) {
            surviving_quads.push(q);
            surviving_regions.push(r);
        }
    }

    let (
        work_positions,
        work_uvs,
        work_joint_ids,
        work_joint_wts,
        work_quads,
        work_regions,
        morph_sources,
    ) = if spec.lod == LodLevel::Lod0Hero && !surviving_quads.is_empty() {
        let sub = subdivide_catmull_clark(
            &deformed,
            &cm.uvs,
            &cm.joint_indices,
            &cm.joint_weights,
            &surviving_quads,
            &surviving_regions,
        );
        (
            sub.positions,
            sub.uvs,
            sub.joint_indices,
            sub.joint_weights,
            sub.quads,
            sub.face_regions,
            Some(sub.morph_sources),
        )
    } else {
        (
            deformed.clone(),
            cm.uvs.clone(),
            cm.joint_indices.clone(),
            cm.joint_weights.clone(),
            surviving_quads,
            surviving_regions,
            None,
        )
    };

    // 6. Compact active vertices & triangulate quads.
    let mut old_to_new: Vec<Option<u32>> = vec![None; work_positions.len()];
    let mut new_positions = Vec::with_capacity(work_positions.len());
    let mut new_uvs = Vec::with_capacity(work_positions.len());
    let mut new_joint_indices = Vec::with_capacity(work_positions.len());
    let mut new_joint_weights = Vec::with_capacity(work_positions.len());
    let mut new_to_old: Vec<u32> = Vec::with_capacity(work_positions.len());
    let mut indices = Vec::with_capacity(work_quads.len() * 6);

    let mut map_vert = |old_idx: u32| -> u32 {
        if let Some(existing) = old_to_new[old_idx as usize] {
            return existing;
        }
        let new_idx = new_positions.len() as u32;
        old_to_new[old_idx as usize] = Some(new_idx);
        new_to_old.push(old_idx);
        new_positions.push(work_positions[old_idx as usize]);
        new_uvs.push(work_uvs[old_idx as usize]);
        new_joint_indices.push(work_joint_ids[old_idx as usize]);
        new_joint_weights.push(normalize_weights(work_joint_wts[old_idx as usize]));
        new_idx
    };

    let mut body_regions = Vec::with_capacity(work_quads.len() * 2);
    for (&quad, &region) in work_quads.iter().zip(&work_regions) {
        let a = map_vert(quad[0]);
        let b = map_vert(quad[1]);
        let c = map_vert(quad[2]);
        indices.extend_from_slice(&[a, b, c]);
        body_regions.push(region);
        if quad[2] != quad[3] {
            let d = map_vert(quad[3]);
            indices.extend_from_slice(&[a, c, d]);
            body_regions.push(region);
        }
    }

    // 7. Compute smooth welded normals BEFORE repairing UV-seam triangles so normals
    //    stay 100% seamless across neck/back-of-head UV island boundaries.
    let mut normals = compute_smooth_normals(&new_positions, &indices);
    // The skin as one surface, before the seams are cut: a shape's normals are worked out
    // over it, as these are, and each vertex cut off a seam is the one it was cut from.
    let welded = (indices.clone(), new_positions.len(), normals.clone());
    let mut cut_from: Vec<u32> = (0..new_positions.len() as u32).collect();

    // Repair faces that reach across a UV seam (the hm08 neck, jaw and ear seams): give
    // each stray corner its own vertex on the island of the others, so no face draws
    // a strip of the atlas across the skin in Bevy, glTF or the offline look-dev.
    let max_density = seam_density_bound(&new_positions, &new_uvs, &indices);
    let on_seam = seam_vertices(&new_positions, &new_uvs, &indices, max_density);
    for tri in indices.as_chunks_mut::<3>().0 {
        let corners = tri.map(|i| (new_positions[i as usize], new_uvs[i as usize]));
        let stray = tri.map(|i| on_seam[i as usize]);
        let Some(moved) = seam_repair(corners, stray, max_density) else {
            continue;
        };
        for (slot, target_uv) in moved.into_iter().enumerate() {
            let Some(target_uv) = target_uv else {
                continue;
            };
            let orig = tri[slot] as usize;
            let dup_idx = new_positions.len() as u32;
            new_positions.push(new_positions[orig]);
            normals.push(normals[orig]);
            new_uvs.push(target_uv);
            new_joint_indices.push(new_joint_indices[orig]);
            new_joint_weights.push(new_joint_weights[orig]);
            new_to_old.push(new_to_old[orig]);
            cut_from.push(cut_from[orig]);
            tri[slot] = dup_idx;
        }
    }

    let mut tangents = compute_mikktspace_tangents(&new_positions, &normals, &new_uvs, &indices);

    // Where another's head leaves the body as it is, the skin is the body's in every
    // respect: its normals and tangents are taken from the body as it is, so they do not
    // hang on how MikkTSpace weighs the faces round a vertex.
    if let Some((reach, plain)) = &kept {
        let key = |p: Vec3, uv: Vec2| [p.x, p.y, p.z, uv.x, uv.y].map(f32::to_bits);
        let body = &plain.body_mesh;
        let mut as_it_is = std::collections::HashMap::new();
        for (vertex, (&p, &uv)) in body.positions.iter().zip(&body.uvs).enumerate() {
            as_it_is
                .entry(key(p, uv))
                .or_insert((body.normals[vertex], body.tangents[vertex]));
        }
        let held_at = |canonical: u32| reach.get(canonical as usize).is_some_and(|r| *r == 0.0);
        for (vertex, &work) in new_to_old.iter().enumerate() {
            let is_held = match &morph_sources {
                None => held_at(work),
                Some(sources) => match sources[work as usize] {
                    MorphSource::Vertex(v) => held_at(v),
                    MorphSource::Edge(a, b) => held_at(a) && held_at(b),
                    MorphSource::Face(q) => q.iter().all(|&v| held_at(v)),
                },
            };
            if let Some(&(normal, tangent)) = is_held
                .then(|| as_it_is.get(&key(new_positions[vertex], new_uvs[vertex])))
                .flatten()
            {
                normals[vertex] = normal;
                tangents[vertex] = tangent;
            }
        }
    }

    // 8. Transfer runtime Expression & Corrective morph targets onto surviving/subdivided vertices.
    let mut morph_targets = Vec::new();
    let mut coarse_scratch = vec![Vec3::ZERO; v_count];
    for morph in &pack.morphs {
        if morph.category == MorphCategory::Identity {
            continue;
        }
        if spec.lod == LodLevel::Lod0Hero
            && new_positions.len() > 20_000
            && !HERO_CORE_ARKIT.contains(&morph.name.as_str())
        {
            continue;
        }
        coarse_scratch.fill(Vec3::ZERO);
        for &delta in &morph.deltas {
            if let Some(slot) = coarse_scratch.get_mut(delta.vertex as usize) {
                *slot = morph.decode_delta(delta) * height_scale;
            }
        }

        let mut pos_deltas = vec![Vec3::ZERO; new_positions.len()];
        let mut any_hit = false;
        if let Some(sources) = &morph_sources {
            for (new_idx, &work_idx) in new_to_old.iter().enumerate() {
                let d = match sources[work_idx as usize] {
                    MorphSource::Vertex(v) => coarse_scratch[v as usize],
                    MorphSource::Edge(a, b) => {
                        (coarse_scratch[a as usize] + coarse_scratch[b as usize]) * 0.5
                    }
                    MorphSource::Face(q) => {
                        if q[2] == q[3] {
                            (coarse_scratch[q[0] as usize]
                                + coarse_scratch[q[1] as usize]
                                + coarse_scratch[q[2] as usize])
                                / 3.0
                        } else {
                            (coarse_scratch[q[0] as usize]
                                + coarse_scratch[q[1] as usize]
                                + coarse_scratch[q[2] as usize]
                                + coarse_scratch[q[3] as usize])
                                * 0.25
                        }
                    }
                };
                if d.length_squared() > 1e-10 {
                    pos_deltas[new_idx] = d;
                    any_hit = true;
                }
            }
        } else {
            for (new_idx, &old_idx) in new_to_old.iter().enumerate() {
                let d = coarse_scratch[old_idx as usize];
                if d.length_squared() > 1e-10 {
                    pos_deltas[new_idx] = d;
                    any_hit = true;
                }
            }
        }

        // Over the skin as one surface: worked out over the faces left after the seams are
        // cut, a vertex on a seam has the faces of one side only, and its normal turns by
        // up to the whole way round under any shape at all, however little it moves it.
        let normal_deltas = if any_hit {
            let (welded_indices, welded_count, welded_normals) = &welded;
            let morphed_pos: Vec<Vec3> = new_positions[..*welded_count]
                .iter()
                .zip(&pos_deltas)
                .map(|(&p, &d)| p + d)
                .collect();
            let morphed_normals = compute_smooth_normals(&morphed_pos, welded_indices);
            cut_from
                .iter()
                .map(|&from| morphed_normals[from as usize] - welded_normals[from as usize])
                .collect()
        } else {
            vec![Vec3::ZERO; new_positions.len()]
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
            base_color: spec.appearance.skin_albedo_linear(),
            metallic: 0.0,
            roughness: spec.appearance.skin_roughness.clamp(0.25, 0.85),
            ior: 1.4,
            clearcoat: 0.05,
            clearcoat_roughness: 0.45,
        },
    )
    .with_param("melanin", MaterialParam::Float(spec.appearance.melanin))
    .with_param(
        "hemoglobin",
        MaterialParam::Float(spec.appearance.hemoglobin),
    );

    let body_mesh = BakedMesh {
        name: "human_body".into(),
        positions: new_positions,
        normals,
        tangents,
        uvs: new_uvs,
        indices,
        joint_indices: new_joint_indices,
        joint_weights: new_joint_weights,
        morph_targets,
        material: skin_material,
    };

    // 9. Build auxiliary anatomical submeshes (teeth, tongue), with the shapes that move them.
    let aux_meshes: Vec<BakedMesh> = pack
        .aux_submeshes
        .iter()
        .map(|aux| build_aux_mesh(aux, pack, &deformed, &skeleton, height_scale))
        .collect();

    Ok(GeneratedCharacter {
        spec: spec.clone(),
        deformed_canonical_positions: deformed,
        body_mesh,
        body_regions,
        aux_meshes,
        eyes,
        skeleton,
        sockets,
        colliders,
        hidden_regions,
    })
}

/// The least a shape must move a part of the mouth to be kept on it, in metres. The
/// pack's `mouthFunnel` moves the front teeth by a tenth of a millimetre.
const AUX_SHAPE_LEAST_M: f32 = 0.0005;

fn build_aux_mesh(
    aux: &AuxSubmeshTemplate,
    pack: &BodyPack,
    deformed: &[Vec3],
    skeleton: &FittedSkeleton,
    height_scale: f32,
) -> BakedMesh {
    let cm = &pack.mesh;
    let head_bone = skeleton.find_any_bone(&["head", "neck_01"]).unwrap_or(0);
    let mut remap: Vec<Option<u32>> = vec![None; deformed.len()];
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();
    let mut indices = Vec::with_capacity(aux.quads.len() * 6);

    let mut get_v = |old: u32| -> u32 {
        if let Some(n) = remap[old as usize] {
            return n;
        }
        let n = positions.len() as u32;
        remap[old as usize] = Some(n);
        positions.push(deformed[old as usize]);
        uvs.push(cm.uvs[old as usize]);
        let w = cm.joint_weights[old as usize];
        let sum: f32 = w.iter().sum();
        if sum > 1e-4 {
            joint_indices.push(cm.joint_indices[old as usize]);
            joint_weights.push(normalize_weights(w));
        } else {
            joint_indices.push([head_bone, 0, 0, 0]);
            joint_weights.push([1.0, 0.0, 0.0, 0.0]);
        }
        n
    };

    for &q in &aux.quads {
        let a = get_v(q[0]);
        let b = get_v(q[1]);
        let c = get_v(q[2]);
        indices.extend_from_slice(&[a, b, c]);
        if q[2] != q[3] {
            let d = get_v(q[3]);
            indices.extend_from_slice(&[a, c, d]);
        }
    }

    // On a closed mouth the front teeth sit flush behind the lips and show through
    // the seam between them as a pale line. Two millimetres back, they clear it.
    if aux.name.contains("teeth") {
        for position in &mut positions {
            position.z -= TEETH_RECESS_M;
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);

    let morph_targets = aux_shapes(pack, &remap, &positions, &normals, &indices, height_scale);

    let fallback = if aux.name.contains("teeth") {
        PbrFallback {
            base_color: [0.78, 0.70, 0.50, 1.0],
            metallic: 0.0,
            roughness: 0.16,
            ior: 1.5,
            clearcoat: 0.65,
            clearcoat_roughness: 0.08,
        }
    } else {
        PbrFallback {
            base_color: [0.46, 0.16, 0.15, 1.0],
            metallic: 0.0,
            roughness: 0.28,
            ior: 1.4,
            clearcoat: 0.45,
            clearcoat_roughness: 0.14,
        }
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
        material: MaterialBinding::new(aux.material_key.clone(), fallback),
    }
}

/// The pack's shapes on a part of the mouth whose vertices are `remap`'s: the lower teeth
/// and the tongue drop with the jaw, and the upper teeth stay with the skull. They are
/// scaled as the skin's are, and a shape that moves the part by less than
/// [`AUX_SHAPE_LEAST_M`] is left off it.
fn aux_shapes(
    pack: &BodyPack,
    remap: &[Option<u32>],
    positions: &[Vec3],
    normals: &[Vec3],
    indices: &[u32],
    height_scale: f32,
) -> Vec<RuntimeMorphTarget> {
    let mut morph_targets = Vec::new();
    for morph in &pack.morphs {
        if morph.category == MorphCategory::Identity {
            continue;
        }
        let mut position_deltas = vec![Vec3::ZERO; positions.len()];
        let mut most = 0.0_f32;
        for &delta in &morph.deltas {
            if let Some(Some(vertex)) = remap.get(delta.vertex as usize) {
                let moved = morph.decode_delta(delta) * height_scale;
                most = most.max(moved.length());
                position_deltas[*vertex as usize] = moved;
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

/// Resolve both simple synthetic phenotype names AND full `MakeHuman`/ANNY
/// multi-dimensional macro phenotype targets (`macro.*` + `sculpt.*`).
#[allow(clippy::too_many_lines)]
fn resolve_identity_weights(spec: &CharacterSpec) -> BTreeMap<String, f32> {
    let mut map = BTreeMap::new();
    let p = &spec.phenotype;

    // 1. Simple synthetic names (preserved for synthetic-humanoid-v1)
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

    // 2. MakeHuman / ANNY continuous macrodetails cube:
    //    sex: -1 = male (1.0), +1 = female (1.0)
    let w_female = f32::midpoint(p.sex, 1.0).clamp(0.0, 1.0);
    let w_male = 1.0 - w_female;

    //    age: child (12y) <-> young (26y) <-> old (78y)
    let (w_child, w_young, w_old) = if p.age <= 26.0 {
        let t = ((p.age - 12.0) / 14.0).clamp(0.0, 1.0);
        (1.0 - t, t, 0.0)
    } else {
        let t = ((p.age - 26.0) / 52.0).clamp(0.0, 1.0);
        (0.0, 1.0 - t, t)
    };

    //    ancestry normalized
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

    //    muscle (-1..1 -> min / average / max) & weight (-1..1 -> min / average / max)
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

    // 3. Regional body & facial sculpt targets (positive -> *_incr, negative -> *_decr)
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
    // The pack's neutral eye opening is narrow for an adult: the iris fills more
    // than half its width, where two fifths is usual. A resting share of the
    // enlarging morph puts `eye_size` 0 at the ordinary proportion.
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

    for (k, &v) in &spec.sculpt_overrides {
        map.insert(k.clone(), v.clamp(-2.0, 2.0));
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

fn normalize_height_and_ground(
    positions: &mut [Vec3],
    body_quads: &[[u32; 4]],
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
    let current_height = (max_y - min_y).max(0.1);
    let scale = target_height_m.clamp(0.5, 3.0) / current_height;
    for p in positions.iter_mut() {
        p.y -= min_y;
        *p *= scale;
    }
    scale
}

fn fit_skeleton(pack: &BodyPack, deformed: &[Vec3]) -> FittedSkeleton {
    let mut world_heads = Vec::with_capacity(pack.bones.len());
    let mut world_tails = Vec::with_capacity(pack.bones.len());
    for bone in &pack.bones {
        world_heads.push(bone.head.evaluate(deformed));
        world_tails.push(bone.tail.evaluate(deformed));
    }

    let mut bones = Vec::with_capacity(pack.bones.len());
    for (idx, tpl) in pack.bones.iter().enumerate() {
        let world_pos = world_heads[idx];
        let world_tail = world_tails[idx];
        let local_translation = match tpl.parent {
            Some(p) => world_pos - world_heads[p as usize],
            None => world_pos,
        };
        let inverse_bind_matrix = Mat4::from_translation(-world_pos);
        bones.push(FittedBone {
            name: tpl.name.clone(),
            parent: tpl.parent,
            world_position: world_pos,
            world_tail,
            local_translation,
            local_rotation: Quat::IDENTITY,
            inverse_bind_matrix,
        });
    }
    FittedSkeleton { bones }
}

fn fit_sockets(pack: &BodyPack, deformed: &[Vec3], skeleton: &FittedSkeleton) -> SocketTable {
    let mut sockets = BTreeMap::new();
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
            Vec3::X
        };
        let y_axis = z_axis.cross(x_axis).normalize();
        let world_rot = Quat::from_mat3(&Mat3::from_cols(x_axis, y_axis, z_axis)).normalize();

        let local_translation = origin - parent_bone.world_position;
        let local_rotation = world_rot;

        sockets.insert(
            tpl.id,
            SolvedSocket {
                id: tpl.id,
                parent_bone: tpl.parent_bone,
                world_translation: origin,
                world_rotation: world_rot,
                local_translation,
                local_rotation,
            },
        );
    }
    SocketTable { sockets }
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
///
/// Islands differ in scale, the face being the densest, but an edge that jumps
/// between islands covers many times more than any of them. Three times the 90th
/// percentile sits between the two.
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

/// Whether a face covers more than `max_density` of UV per metre along any edge, as
/// only a face reaching across a UV seam does. See [`seam_density_bound`].
#[must_use]
pub fn crosses_uv_seam(corners: [(Vec3, Vec2); 3], max_density: f32) -> bool {
    (0..3).any(|i| uv_density(corners[i], corners[(i + 1) % 3]) > max_density)
}

/// Marks the vertices that lie on a UV seam and so carry a UV that belongs to no island.
///
/// The pack keeps one UV per vertex. A vertex on a seam has one per side, and the
/// pack stores a blend of them: a point between the islands, or in the middle of one.
/// Most edges leaving such a vertex cover more than `max_density` of UV per metre;
/// its neighbours beside the seam have only the few edges that lead to it.
fn seam_vertices(positions: &[Vec3], uvs: &[Vec2], indices: &[u32], max_density: f32) -> Vec<bool> {
    // Per vertex: edges over the bound, and all edges.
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

/// New UVs for the corners of a face that reaches across a UV seam, or `None` if it does not.
///
/// Such a face spans the atlas and draws whatever lies between: a streak of lip or
/// hair colour on the jaw. Its corners marked `stray` (see [`seam_vertices`]) carry no
/// usable UV and take one from the corners that do. With none marked, the corner
/// facing the soundest edge is the one on the other island. In every case the face
/// ends up sampling one spot of skin.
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
        // All three are placed, or none is: go by the edges alone.
        _ => {
            // Edge `i` runs from corner `i` to the next and faces corner `i + 2`.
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
        // Where the UVs of a face collapse, MikkTSpace hands back +X whatever the
        // surface faces. A tangent along the normal leaves no bitangent, and the
        // normal-mapped surface shades black.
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

    /// Two corners 5 mm apart on one island; `stray_uv` places the third.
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
        // The first two corners lie on a seam and agree with each other; the edge
        // between them looks sound, but it is the third corner that is right.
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
        // A fan of four faces round vertex 0, whose UV is far from its neighbours'.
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
        // Twenty faces at one UV unit per metre and one that jumps across the atlas.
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
        // A triangle facing +X whose three corners share one UV.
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

    /// The pack the game cooks people from, where it has been made. It is not in the
    /// repository; without it the tests that need its teeth and its seams say so and pass.
    fn canonical_pack() -> Option<BodyPack> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/people/canonical.bodypack");
        match std::fs::read(path) {
            Ok(bytes) => Some(crate::decode_body_pack(&bytes).expect("the pack decodes")),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("no canonical.bodypack: run `ashlar-people-packer` to make one");
                None
            }
            Err(err) => panic!("reading the pack: {err}"),
        }
    }

    /// Each of `shape`'s position deltas on `mesh`, by vertex, or zero where it has none.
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
                    // The lower row moves and the upper does not.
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
                // By about what the skin nearest them moves, for most of them: the tips
                // of the lower teeth are nearest the upper lip, which stays.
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
        // A blink moves nothing below the eyes, so no normal there turns with it.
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
}
