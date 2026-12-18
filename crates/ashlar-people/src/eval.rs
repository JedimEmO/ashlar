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
    hero_rig::{HeroRig, hero_rig},
    mask::{BodyRegion, BodyRegionMask, RegionSet},
    material::{MaterialBinding, MaterialParam, PbrFallback},
    pack::{
        AuxMorphPolicy, AuxSubmeshTemplate, BodyPack, BoneRole, BoneTemplate, EyeTemplate,
        HeightPolicy, MorphCategory, PackAbility, SliderRule, SocketId, TwistDriver,
    },
    reshape::Reshape,
    spec::{CharacterSpec, LodLevel, RigProfile},
    species::{SpeciesPart, Tusks},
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
    /// Vertex colours, linear with alpha, that the material's base colour is multiplied
    /// by. Empty for a mesh with none, as every mesh the library makes is: a pack's own
    /// parts bring theirs.
    pub colors: Vec<[f32; 4]>,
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

    /// The bone that plays the part the library's bone called `name` plays: the one with
    /// the role that name stands for, such as the last bone of the spine for `spine_03`
    /// or the left forearm for `lowerarm_l`, whatever this skeleton calls it. A name
    /// that stands for no single bone, a finger's or a twist bone's, is looked up as it
    /// is spelt.
    pub fn find_standard(&self, name: &str) -> Option<u16> {
        let role = crate::hero_rig::infer_bone_role(name).filter(|role| {
            !matches!(
                role,
                BoneRole::Root | BoneRole::Twist | BoneRole::Finger { .. } | BoneRole::Custom(_)
            )
        });
        role.and_then(|role| self.find_role(&role))
            .or_else(|| self.find_bone(name))
    }

    /// The first of `candidates` that [`Self::find_standard`] finds.
    pub fn find_any_standard(&self, candidates: &[&str]) -> Option<u16> {
        candidates.iter().find_map(|name| self.find_standard(name))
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
    /// The [`BodyPack::materials`] index of each triangle of `body_mesh`. Empty for a pack
    /// drawn in the library's human skin.
    pub body_material_ids: Vec<u16>,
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

/// How far up the neck past the first ring of vertices from where it meets the shoulders,
/// in metres, another person's head leaves the body's neck as it is, so the edge and the
/// normals along it are the body's. A pack's `head_swap` can set its own.
const NECK_HELD_M: f32 = 0.015;

/// How far up the neck another person's head has its own shape whole: about the line of
/// the jaw at the front and the base of the skull behind. A pack's `head_swap` can set
/// its own.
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
/// The head and neck regions `pack.head_swap` declares (or
/// [`BodyRegionMask::HEAD_AND_NECK`]) are the shape `head` gives them at the body's
/// height, with the teeth, the tongue and the eyes in it, set where the body's head is.
/// Down the neck that shape gives way to the body's, which it is wholly where the neck
/// meets the shoulders: the vertices there, and the normals and tangents of the skin
/// along that edge, are the body's own on both `Lod1Gameplay` and `Lod0Hero`. The rest of
/// the body, the skeleton, the sockets and the colliders are what [`generate_character`]
/// makes of `body`, so anything cut for that body fits.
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

struct ExpressionSpace {
    held: BTreeMap<String, f32>,
    motion: Option<crate::face::Motion>,
}
impl ExpressionSpace {
    fn delta(&self, pack: &BodyPack, vertex: u32, by: Vec3) -> Vec3 {
        self.motion
            .as_ref()
            .map_or(by, |m| m.delta(pack, vertex, by))
    }
}

/// Deformed rest positions, height scale, and any resting expression morph
/// weights that were baked via `spec.sculpt_overrides`.
struct DeformedRest {
    positions: Vec<Vec3>,
    height_scale: f32,
    expressions: ExpressionSpace,
    /// What the pack's reshape sliders did beside moving the vertices, if any did.
    reshape: Option<Reshape>,
}

fn deform(pack: &BodyPack, spec: &CharacterSpec, rigging: &Rigging<'_>) -> DeformedRest {
    let cm = &pack.mesh;
    // 1. Identity morphs, and the resting expressions in `sculpt_overrides`.
    let mut deformed = cm.positions.clone();
    let weights = resolve_identity_weights(pack, spec);
    let mut expressions = ExpressionSpace {
        held: BTreeMap::new(),
        motion: crate::face::Motion::of(pack, &weights),
    };
    for morph in &pack.morphs {
        let is_override = spec.sculpt_overrides.contains_key(morph.name.as_str());
        if morph.category != MorphCategory::Identity && !is_override {
            continue;
        }
        if let Some(&w) = weights.get(morph.name.as_str())
            && w.abs() > 1e-5
        {
            if morph.category != MorphCategory::Identity {
                expressions.held.insert(morph.name.clone(), w);
            }
            for &delta in &morph.deltas {
                if let Some(pos) = deformed.get_mut(delta.vertex as usize) {
                    let by = morph.decode_delta(delta);
                    let shifted = if morph.category == MorphCategory::Identity {
                        by
                    } else {
                        expressions.delta(pack, delta.vertex, by)
                    };
                    *pos += shifted * w;
                }
            }
        }
    }

    // 1b. The pieces of the body the pack's reshape sliders grow and shrink, about the
    //     bones where the shapes above leave them.
    let reshape = crate::reshape::reshape(
        rigging.bones,
        &pack.sliders,
        &|slider| pack.slider_value(slider, spec),
        &mut deformed,
        rigging.joint_indices,
        rigging.joint_weights,
    );

    // 2. A slight, seeded asymmetry, where the figure's controls apply: a character
    //    without them is drawn as it was made.
    if pack.has(PackAbility::FigureShapes) && spec.phenotype.asymmetry > 1e-4 {
        apply_subtle_asymmetry(&mut deformed, spec.seed, spec.phenotype.asymmetry);
    }

    // 3. The standing height, measured on the body's vertices, and the feet on y = 0.
    let height_scale = apply_height_policy(
        &mut deformed,
        &cm.quads,
        &pack.aux_submeshes,
        pack.height_policy,
        spec.phenotype.height_m,
    );

    if pack.has(PackAbility::FigureShapes) {
        crate::figure::fit_missing_targets(pack, spec, &mut deformed);
    }
    DeformedRest {
        positions: deformed,
        height_scale,
        expressions,
        reshape,
    }
}

/// Puts the head and neck `theirs` gives the pack's vertices onto `deformed`, with their
/// head where `deformed` has its own, giving way down the neck to `deformed` as it is.
/// Returns how much of each vertex is the head's, as [`head_reach`] has it, and the
/// height scale and resting expressions of the head's own shape.
fn put_head(
    pack: &BodyPack,
    rigging: &Rigging<'_>,
    deformed: &mut [Vec3],
    body_scale: f32,
    theirs: &CharacterSpec,
) -> (Vec<f32>, f32, ExpressionSpace) {
    let head_rest = deform(pack, theirs, rigging);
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
            bone.head
                .evaluate_scaled(&head_rest.positions, head_rest.height_scale)
                - bone.head.evaluate_scaled(deformed, body_scale)
        });
    let reach = head_reach(pack, deformed);
    for ((position, target), &r) in deformed.iter_mut().zip(&head_rest.positions).zip(&reach) {
        if r > 0.0 {
            *position += (*target - shift - *position) * r;
        }
    }
    (reach, head_rest.height_scale, head_rest.expressions)
}

/// How much each of the pack's vertices is the head's: 0 on the body, along the edge where
/// the neck meets it and on the ring next to that, rising to 1 by [`NECK_FREE_M`] up the
/// neck (or the pack's `head_swap` distances), measured over the skin. A vertex on no
/// face of the skin, a tooth or an eye, is as much the head's as the nearest that is.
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
            let t = ((distance[vertex] - held_m) / (free_m - held_m)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        })
        .collect();

    // The teeth, the tongue and the eyes follow the skin nearest them.
    let skin = SkinGrid::new(
        positions,
        (0..count).filter(|&vertex| in_head[vertex] || on_body[vertex]),
    );
    for vertex in 0..count {
        if in_head[vertex] || on_body[vertex] {
            continue;
        }
        if let Some(nearest) = skin.nearest(positions[vertex]) {
            reach[vertex] = reach[nearest];
        }
    }
    reach
}

/// Skin vertices bucketed in a grid of 3 cm cells, for nearest-vertex lookups.
struct SkinGrid<'a> {
    positions: &'a [Vec3],
    vertices: Vec<usize>,
    cells: HashMap<[i32; 3], Vec<usize>>,
}

impl<'a> SkinGrid<'a> {
    const CELL_M: f32 = 0.03;
    /// Shells searched before a brute-force scan: 24 cm around the point.
    const MAX_SHELL: i32 = 8;

    fn new(positions: &'a [Vec3], vertices: impl IntoIterator<Item = usize>) -> Self {
        let vertices: Vec<usize> = vertices.into_iter().collect();
        let mut cells: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
        for &vertex in &vertices {
            cells
                .entry(Self::cell_of(positions[vertex]))
                .or_default()
                .push(vertex);
        }
        Self {
            positions,
            vertices,
            cells,
        }
    }

    fn cell_of(p: Vec3) -> [i32; 3] {
        let cell = |v: f32| (v / Self::CELL_M).floor() as i32;
        [cell(p.x), cell(p.y), cell(p.z)]
    }

    /// The vertex nearest `here`. Shells of cells are searched outwards until no
    /// unsearched cell can hold anything nearer than the best so far: a cell `r` shells
    /// out is at least `(r - 1)` cells away.
    fn nearest(&self, here: Vec3) -> Option<usize> {
        let [cx, cy, cz] = Self::cell_of(here);
        let mut best: Option<(usize, f32)> = None;
        for radius in 0..=Self::MAX_SHELL {
            if let Some((_, d2)) = best {
                let least = (radius - 1) as f32 * Self::CELL_M;
                if least > 0.0 && least * least >= d2 {
                    return best.map(|(vertex, _)| vertex);
                }
            }
            for dx in -radius..=radius {
                for dy in -radius..=radius {
                    for dz in -radius..=radius {
                        if dx.abs().max(dy.abs()).max(dz.abs()) != radius {
                            continue;
                        }
                        let Some(bucket) = self.cells.get(&[cx + dx, cy + dy, cz + dz]) else {
                            continue;
                        };
                        for &vertex in bucket {
                            let d2 = self.positions[vertex].distance_squared(here);
                            if best.is_none_or(|(_, bd)| d2 < bd) {
                                best = Some((vertex, d2));
                            }
                        }
                    }
                }
            }
        }
        // Farther than the shells reach: scan every vertex.
        self.vertices.iter().copied().min_by(|&a, &b| {
            self.positions[a]
                .distance_squared(here)
                .total_cmp(&self.positions[b].distance_squared(here))
        })
    }
}

/// The bones, skin weights and eye bindings a character is baked with: the pack's own,
/// or the hero rig's in their place.
struct Rigging<'a> {
    bones: &'a [BoneTemplate],
    joint_indices: &'a [[u16; 4]],
    joint_weights: &'a [[f32; 4]],
    eyes: Option<&'a [EyeTemplate; 2]>,
}

impl<'a> Rigging<'a> {
    fn new(pack: &'a BodyPack, hero: Option<&'a HeroRig>) -> Self {
        match hero {
            Some(hero) => Self {
                bones: &hero.bones,
                joint_indices: &hero.joint_indices,
                joint_weights: &hero.joint_weights,
                eyes: hero.eyes.as_ref(),
            },
            None => Self {
                bones: &pack.bones,
                joint_indices: &pack.mesh.joint_indices,
                joint_weights: &pack.mesh.joint_weights,
                eyes: pack.eyes.as_ref(),
            },
        }
    }
}

/// The faces left after region culling, with their regions and UV corners.
struct Surviving {
    quads: Vec<[u32; 4]>,
    regions: Vec<BodyRegion>,
    region_ids: Vec<u16>,
    face_uvs: Vec<[u32; 4]>,
    /// Each face's pack material; empty for a pack with none.
    materials: Vec<u16>,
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
    body_material_ids: Vec<u16>,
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
    rigging: &Rigging<'_>,
    deformed: &[Vec3],
    lod: LodLevel,
    surviving: &Surviving,
) -> RestSkinMesh {
    let cm = &pack.mesh;
    let surviving_quads = surviving.quads.as_slice();
    let surviving_regions = surviving.regions.as_slice();
    let surviving_region_ids = surviving.region_ids.as_slice();
    let surviving_face_uvs = surviving.face_uvs.as_slice();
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
            rigging.joint_indices,
            rigging.joint_weights,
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
            rigging.joint_indices,
            rigging.joint_weights,
            surviving_quads,
            surviving_regions,
            surviving_region_ids,
        )
    };

    let split_active = !work_uv_pool.is_empty() && work_face_uvs.len() == work_quads.len();
    // Each face's material, through the subdivision: it puts three faces for a triangle
    // and four for a quad, in the order of the faces they came from.
    let work_materials: Vec<u16> = if surviving.materials.is_empty() || subdiv.is_none() {
        surviving.materials.clone()
    } else {
        surviving_quads
            .iter()
            .zip(&surviving.materials)
            .flat_map(|(quad, &material)| {
                std::iter::repeat_n(material, if quad[2] == quad[3] { 3 } else { 4 })
            })
            .collect()
    };

    // The skin as one surface, before the seams are cut: a shape's normals are worked out
    // over it, as these are, and each vertex cut off a seam is the one it was cut from.
    let mut topo_to_welded: Vec<Option<u32>> = vec![None; work_positions.len()];
    let mut welded_positions = Vec::with_capacity(work_positions.len());
    let mut welded_indices = Vec::with_capacity(work_quads.len() * 6);
    let mut body_regions = Vec::with_capacity(work_quads.len() * 2);
    let mut body_region_ids = Vec::with_capacity(work_quads.len() * 2);
    let mut body_material_ids = Vec::with_capacity(work_materials.len() * 2);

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
        let material = work_materials.get(fi).copied();
        body_material_ids.extend(material);
        if quad[2] != quad[3] {
            let wd = get_welded(quad[3]);
            welded_indices.extend_from_slice(&[wa, wc, wd]);
            body_regions.push(work_regions[fi]);
            body_region_ids.push(work_region_ids[fi]);
            body_material_ids.extend(material);
        }
    }
    let welded_normals = compute_smooth_normals(&welded_positions, &welded_indices);
    let welded_count = welded_positions.len();

    if split_active {
        // A pack with `face_uvs` names each corner's UV: vertices are split by
        // `(work_topo_idx, uv_idx)` and no face reaches across a seam.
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
            body_material_ids,
            render_to_work,
            render_keys,
            welded_indices,
            welded_count,
            welded_normals,
            cut_from,
            subdiv,
        };
    }

    // One UV per vertex: repair faces that reach across a UV seam (the hm08 neck, jaw and
    // ear seams) by giving each stray corner its own vertex on the island of the others,
    // so no face draws a strip of the atlas across the skin in Bevy, glTF or the offline
    // look-dev.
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
        body_material_ids,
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
    pack: &BodyPack,
    spec: &CharacterSpec,
    head: Option<&CharacterSpec>,
    hidden_regions: BodyRegionMask,
) -> Result<GeneratedCharacter, EvalError> {
    // A species holds the spec inside its ranges first. A spec with no species is used as
    // it is, so a human is made as before species existed.
    let shaped_body = spec.shaped();
    let spec: &CharacterSpec = &shaped_body;
    let shaped_head = head.map(CharacterSpec::shaped);
    let head = shaped_head.as_deref();

    // `RigProfile::HeroRig` adds twist and eye bones. Only the bones, skin weights and
    // eye bindings are built anew; the pack's mesh and morphs are read where they are.
    let hero = if spec.rig == RigProfile::HeroRig {
        hero_rig(pack)
    } else {
        None
    };
    let rigging = Rigging::new(pack, hero.as_ref());

    let cm = &pack.mesh;
    let v_count = cm.positions.len();
    if cm.uvs.len() != v_count
        || rigging.joint_indices.len() != v_count
        || rigging.joint_weights.len() != v_count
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
    if rigging.bones.len() > MAX_JOINTS {
        return Err(EvalError::TooManyBones(rigging.bones.len()));
    }

    // 1 to 3. Identity morphs, asymmetry, height and figure fitting for the body.
    let body_rest = deform(pack, spec, &rigging);
    let mut body_positions = body_rest.positions;
    let reshape = body_rest.reshape.as_ref();

    // 4. The skeleton's landmarks can be on the skin. Fix the pivots
    // before soft tissue moves those points, then fit surface attachments.
    let scale = body_rest.height_scale;
    let skeleton = fit_skeleton(rigging.bones, &body_positions, scale, reshape)?;
    contour(pack, spec, reshape, scale, &mut body_positions);
    let mut deformed = body_positions.clone();
    let sockets = fit_sockets(pack, &deformed, &skeleton, scale);
    let colliders = fit_colliders(pack, &deformed, &skeleton);

    // Optional head swap: check whether the head spec genuinely differs on head-shaping fields.
    let head_differs = head.is_some_and(|h| {
        let mut norm_h = h.clone();
        norm_h.phenotype.height_m = spec.phenotype.height_m;
        norm_h.rig = spec.rig;
        norm_h.lod = spec.lod;
        norm_h != *spec
    });

    let (active_spec, head_reach_opt, morph_height_scale, expressions) = if head_differs {
        let h = head.expect("head_differs implies head is Some");
        let mut theirs = h.clone();
        theirs.phenotype.height_m = spec.phenotype.height_m;
        theirs.rig = spec.rig;
        theirs.lod = spec.lod;
        let (reach, head_scale, head_baked) = put_head(
            pack,
            &rigging,
            &mut deformed,
            body_rest.height_scale,
            &theirs,
        );
        (theirs, Some(reach), head_scale, head_baked)
    } else if let Some(h) = head {
        let mut theirs = h.clone();
        theirs.phenotype.height_m = spec.phenotype.height_m;
        theirs.rig = spec.rig;
        theirs.lod = spec.lod;
        (theirs, None, body_rest.height_scale, body_rest.expressions)
    } else {
        (
            spec.clone(),
            None,
            body_rest.height_scale,
            body_rest.expressions,
        )
    };

    let eyes = rigging
        .eyes
        .map(|[l, r]| [fit_eye(l, &deformed), fit_eye(r, &deformed)]);

    // 5. Filter surviving (unculled) quads by the humanoid regions hidden.
    let mut surviving = Surviving {
        quads: Vec::with_capacity(cm.quads.len()),
        regions: Vec::with_capacity(cm.quads.len()),
        region_ids: Vec::with_capacity(cm.quads.len()),
        face_uvs: Vec::with_capacity(cm.face_uvs.len()),
        materials: Vec::with_capacity(cm.face_materials.len()),
    };
    let has_face_uvs = cm.face_uvs.len() == cm.quads.len();
    let has_materials = cm.face_materials.len() == cm.quads.len();

    for (fi, (&q, &r)) in cm.quads.iter().zip(&cm.face_regions).enumerate() {
        let rid = cm
            .face_region_ids
            .get(fi)
            .copied()
            .unwrap_or_else(|| u16::from(r as u8));
        let culled = hidden_regions.contains(r);
        if !culled {
            surviving.quads.push(q);
            surviving.regions.push(r);
            surviving.region_ids.push(rid);
            if has_face_uvs {
                surviving.face_uvs.push(cm.face_uvs[fi]);
            }
            if has_materials {
                surviving.materials.push(cm.face_materials[fi]);
            }
        }
    }

    // 6-7. Build rest skin mesh (split-seam natively or legacy seam_repair) + normals/tangents.
    let mut skin = build_rest_skin_mesh(pack, &rigging, &deformed, active_spec.lod, &surviving);

    // Where another's head leaves the body as it is, the skin is the body's in every
    // respect: its normals and tangents are taken from the body as it is, so they do not
    // hang on how MikkTSpace weighs the faces round a vertex. Vertices are matched by
    // `(work_topo_idx, uv_key)`, on `Lod1Gameplay` and `Lod0Hero` alike.
    if let Some(reach) = &head_reach_opt {
        let plain =
            build_rest_skin_mesh(pack, &rigging, &body_positions, active_spec.lod, &surviving);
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
        let delta_scale =
            morph_height_scale * unbaked_share(&expressions.held, morph.name.as_str());

        coarse_scratch.fill(Vec3::ZERO);
        for &delta in &morph.deltas {
            if let Some(slot) = coarse_scratch.get_mut(delta.vertex as usize) {
                let moved =
                    expressions.delta(pack, delta.vertex, morph.decode_delta(delta)) * delta_scale;
                *slot = reshape.map_or(moved, |reshape| reshape.delta(delta.vertex, moved));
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

        // Over the skin as one surface: worked out over the faces left after the seams are
        // cut, a vertex on a seam has the faces of one side only, and its normal turns by
        // up to the whole way round under any shape at all, however little it moves it.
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

    let skin_material = if let Some(first) = pack.materials.first() {
        // The pack's own materials, by face in `body_material_ids`; the first stands for
        // the whole where one binding is read.
        pack_binding(0, first)
    } else {
        human_skin(&active_spec)
    };

    // The pack's own colours, where the skin is drawn as the pack has it: a surface
    // subdivided has vertices the pack gave no colour.
    let body_colors = if skin.subdiv.is_none() {
        pack_colors(pack, skin.render_to_work.iter().copied())
    } else {
        Vec::new()
    };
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
        colors: body_colors,
    };

    // 9. Build auxiliary anatomical submeshes with consistent morph filtering.
    let mut aux_meshes: Vec<BakedMesh> = pack
        .aux_submeshes
        .iter()
        .map(|aux| {
            build_aux_mesh(
                aux,
                pack,
                &rigging,
                &deformed,
                &skeleton,
                &Deltas {
                    expressions: &expressions,
                    scale: &|morph| morph_height_scale * unbaked_share(&expressions.held, morph),
                    reshape,
                },
                filter_hero,
            )
        })
        .collect();

    // 10. The parts the head's species grows.
    if let Some(species) = &active_spec.species {
        for part in &species.parts {
            let built = match part {
                SpeciesPart::Tusks(tusks) => build_tusks(
                    tusks,
                    pack,
                    &rigging,
                    &deformed,
                    active_spec.phenotype.height_m,
                    &|morph| morph_height_scale * unbaked_share(&expressions.held, morph),
                    filter_hero,
                ),
            };
            aux_meshes.extend(built);
        }
    }

    Ok(GeneratedCharacter {
        spec: active_spec,
        deformed_canonical_positions: deformed,
        body_mesh,
        body_regions: skin.body_regions,
        body_region_ids: skin.body_region_ids,
        body_material_ids: skin.body_material_ids,
        aux_meshes,
        eyes,
        skeleton,
        sockets,
        colliders,
        hidden_regions,
    })
}

/// The key of the binding a part drawn in a pack's own material carries: `pack:` and the
/// material's index in [`BodyPack::materials`].
pub const PACK_MATERIAL_KEY: &str = "pack:";

/// The binding of the pack's material `index`.
fn pack_binding(index: usize, material: &crate::pack::PackMaterial) -> MaterialBinding {
    MaterialBinding::new(
        format!("{PACK_MATERIAL_KEY}{index}"),
        PbrFallback {
            base_color: material.base_color,
            metallic: material.metallic,
            roughness: material.roughness,
            ior: 1.5,
            clearcoat: 0.0,
            clearcoat_roughness: 0.5,
        },
    )
}

/// The library's human skin, in the colouring `spec` gives it.
fn human_skin(active_spec: &CharacterSpec) -> MaterialBinding {
    MaterialBinding::new(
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
    )
}

/// The share of an expression morph still to play at runtime. A resting expression
/// baked into the rest positions (`AdultBase`'s `eyeBlinkLeft` at 0.036) is taken off, so
/// the morph at 1.0 reaches the full expression and not 1.036 of it.
fn unbaked_share(baked_expr_weights: &BTreeMap<String, f32>, morph: &str) -> f32 {
    let baked = baked_expr_weights.get(morph).copied().unwrap_or(0.0);
    if baked > 0.0 && baked < 1.0 {
        1.0 - baked
    } else {
        1.0
    }
}

/// The least a shape must move an auxiliary submesh to be kept on it, in metres. The
/// hm08 pack's `mouthFunnel` moves the front teeth by a tenth of a millimetre.
const AUX_SHAPE_LEAST_M: f32 = 0.0005;

/// The pack's colours at its vertices `canon`, or none for a pack without them or where
/// every one is white and so changes nothing.
#[allow(
    clippy::float_cmp,
    reason = "white as a file writes it, exactly one in each channel"
)]
fn pack_colors(pack: &BodyPack, canon: impl Iterator<Item = u32>) -> Vec<[f32; 4]> {
    let all = &pack.mesh.colors;
    if all.is_empty() {
        return Vec::new();
    }
    let colors: Vec<[f32; 4]> = canon
        .map(|vertex| all.get(vertex as usize).copied().unwrap_or([1.0; 4]))
        .collect();
    if colors.iter().all(|color| *color == [1.0; 4]) {
        Vec::new()
    } else {
        colors
    }
}

/// How a shape's deltas are taken onto a character: `scale` times for the shape of that
/// name, and stretched as the reshaped body is where each is.
struct Deltas<'a> {
    expressions: &'a ExpressionSpace,
    scale: &'a dyn Fn(&str) -> f32,
    reshape: Option<&'a Reshape>,
}

fn build_aux_mesh(
    aux: &AuxSubmeshTemplate,
    pack: &BodyPack,
    rigging: &Rigging<'_>,
    deformed: &[Vec3],
    skeleton: &FittedSkeleton,
    deltas: &Deltas<'_>,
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
        let w = rigging.joint_weights[old as usize];
        let sum: f32 = w.iter().sum();
        if sum > 1e-4 {
            joint_indices.push(rigging.joint_indices[old as usize]);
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

    // On a closed mouth the front teeth sit flush behind the lips and show through the
    // seam between them as a pale line; the pack's recess (2 mm for teeth) clears it.
    if aux.recess_z.abs() > 1e-7 {
        for position in &mut positions {
            position.z -= aux.recess_z;
        }
    }

    // The normals its faces give, and over them the ones the pack's source drew it with.
    let mut normals = compute_smooth_normals(&positions, &indices);
    if cm.normals.len() == cm.positions.len() {
        for (normal, &canon) in normals.iter_mut().zip(&new_to_canon) {
            if let Some(own) = cm.normals[canon as usize].try_normalize() {
                *normal = deltas
                    .reshape
                    .map_or(own, |reshape| reshape.normal(canon, own));
            }
        }
    }
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    let colors = pack_colors(pack, new_to_canon.iter().copied());

    let morph_targets = match aux.morph_policy {
        AuxMorphPolicy::PackMatched => aux_shapes(
            pack,
            &new_to_canon,
            &positions,
            &normals,
            &indices,
            deltas,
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
        material: match aux.material {
            Some(index) => pack_binding(usize::from(index), &pack.materials[usize::from(index)]),
            None => MaterialBinding::new(aux.material_key.clone(), aux.fallback),
        },
        colors,
    }
}

/// The pack's shapes on an auxiliary part whose vertices are `new_to_canon`'s: the lower
/// teeth and the tongue drop with the jaw, and the upper teeth stay with the skull. They
/// are scaled by `delta_scale` as the skin's are, and a shape that moves the part by less
/// than [`AUX_SHAPE_LEAST_M`] is left off it.
fn aux_shapes(
    pack: &BodyPack,
    new_to_canon: &[u32],
    positions: &[Vec3],
    normals: &[Vec3],
    indices: &[u32],
    deltas: &Deltas<'_>,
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
        let scale = (deltas.scale)(morph.name.as_str());
        let reshape = deltas.reshape;
        let mut position_deltas = vec![Vec3::ZERO; positions.len()];
        let mut most = 0.0_f32;
        for &delta in &morph.deltas {
            if let Some(targets) = canon_to_new.get(&delta.vertex) {
                let moved = deltas
                    .expressions
                    .delta(pack, delta.vertex, morph.decode_delta(delta))
                    * scale;
                let moved = reshape.map_or(moved, |reshape| reshape.delta(delta.vertex, moved));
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

/// The start of the material key of a part a species grows. Such a part is outside the
/// mouth, so the cook does not shade it as the mouth's inside.
pub const SPECIES_PART_KEY: &str = "part:";

/// Rings along a tusk, and corners round each ring.
const TUSK_RINGS: usize = 12;
const TUSK_SIDES: usize = 10;

/// The two tusks `tusks` describes, as one part skinned as the lower teeth at their roots
/// are. Each stands on the front of the lower lip ahead of its root, set into it, and
/// rises in front of the upper lip. Under every shape it moves as the lower lip under it
/// does, so it drops with the jaw and stays on the lip. `None` when the pack lacks the
/// landmarks the tusks grow from.
fn build_tusks(
    tusks: &Tusks,
    pack: &BodyPack,
    rigging: &Rigging<'_>,
    deformed: &[Vec3],
    height_m: f32,
    delta_scale: &dyn Fn(&str) -> f32,
    filter_hero: bool,
) -> Option<BakedMesh> {
    let stature = (height_m / 1.75).clamp(0.3, 3.0);
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();
    // The canonical vertices each tusk vertex moves with.
    let mut roots_of: Vec<usize> = Vec::new();
    let mut root_vertices: Vec<Vec<u32>> = Vec::new();
    for (side_index, root_name) in tusks.roots.iter().enumerate() {
        let rule = pack.landmarks.get(root_name)?;
        let first = *rule.vertices.first()?;
        let root = rule.evaluate(deformed);
        let side = if root.x < 0.0 { -1.0 } else { 1.0 };
        let radius = tusks.radius_m * stature;
        let lips = lip_front(pack, deformed, root, 0.006 * stature).max(root.z);
        let out = lips + radius * 0.6;
        // Set into the lower lip, then up in front of the upper lip.
        let base = Vec3::new(root.x, root.y - 0.005 * stature, lips - radius * 0.5);
        let p0 = base;
        let p1 = Vec3::new(root.x, root.y + tusks.length_m * stature * 0.2, out);
        let p2 = Vec3::new(
            root.x + side * tusks.spread_m * stature * 0.3,
            root.y + tusks.length_m * stature * 0.55,
            out + tusks.lean_m * stature * 0.4,
        );
        let p3 = Vec3::new(
            root.x + side * tusks.spread_m * stature,
            root.y + tusks.length_m * stature,
            out + tusks.lean_m * stature,
        );
        push_tusk_tube(
            [p0, p1, p2, p3],
            radius,
            &mut positions,
            &mut uvs,
            &mut indices,
        );
        let count = positions.len() - roots_of.len();
        let weights = rigging.joint_weights[first as usize];
        let (joints, weights) = if weights.iter().sum::<f32>() > 1e-4 {
            (
                rigging.joint_indices[first as usize],
                normalize_weights(weights),
            )
        } else {
            let head = pack.bone_by_role(&BoneRole::Head).unwrap_or(0);
            ([head, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
        };
        joint_indices.extend(std::iter::repeat_n(joints, count));
        joint_weights.extend(std::iter::repeat_n(weights, count));
        roots_of.extend(std::iter::repeat_n(side_index, count));
        let lip = lower_lip_under(pack, deformed, base, 4);
        root_vertices.push(if lip.is_empty() {
            rule.vertices.clone()
        } else {
            lip
        });
    }
    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);

    let morph_targets = tusk_shapes(pack, &roots_of, &root_vertices, delta_scale, filter_hero);

    Some(BakedMesh {
        name: "tusks".into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_targets,
        material: MaterialBinding::new(
            format!("{SPECIES_PART_KEY}tusk"),
            PbrFallback {
                base_color: [tusks.color[0], tusks.color[1], tusks.color[2], 1.0],
                metallic: 0.0,
                roughness: 0.42,
                ior: 1.5,
                clearcoat: 0.3,
                clearcoat_roughness: 0.25,
            },
        ),
        colors: Vec::new(),
    })
}

/// The shapes of the tusks: each tusk, whose vertices `roots_of` gives, moves as the mean
/// of its `root_vertices` does under each of the pack's live shapes.
fn tusk_shapes(
    pack: &BodyPack,
    roots_of: &[usize],
    root_vertices: &[Vec<u32>],
    delta_scale: &dyn Fn(&str) -> f32,
    filter_hero: bool,
) -> Vec<RuntimeMorphTarget> {
    let mut morph_targets = Vec::new();
    for morph in &pack.morphs {
        if morph.category == MorphCategory::Identity
            || (filter_hero && !HERO_CORE_ARKIT.contains(&morph.name.as_str()))
        {
            continue;
        }
        let scale = delta_scale(morph.name.as_str());
        let moves: Vec<Vec3> = root_vertices
            .iter()
            .map(|vertices| {
                let mut sum = Vec3::ZERO;
                for delta in &morph.deltas {
                    if vertices.contains(&delta.vertex) {
                        sum += morph.decode_delta(*delta);
                    }
                }
                sum * scale / vertices.len().max(1) as f32
            })
            .collect();
        if moves.iter().all(|m| m.length() < AUX_SHAPE_LEAST_M) {
            continue;
        }
        morph_targets.push(RuntimeMorphTarget {
            name: morph.name.clone(),
            position_deltas: roots_of.iter().map(|&side| moves[side]).collect(),
            normal_deltas: vec![Vec3::ZERO; roots_of.len()],
        });
    }
    morph_targets
}

/// A tube along the cubic curve through `curve`'s four points, `radius` thick for its
/// first third and narrowing to a blunt point, with a cap on the tip.
fn push_tusk_tube(
    curve: [Vec3; 4],
    radius: f32,
    positions: &mut Vec<Vec3>,
    uvs: &mut Vec<Vec2>,
    indices: &mut Vec<u32>,
) {
    let [p0, p1, p2, p3] = curve;
    let point = |t: f32| {
        let u = 1.0 - t;
        p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
    };
    let tangent = |t: f32| {
        let u = 1.0 - t;
        ((p1 - p0) * (3.0 * u * u) + (p2 - p1) * (6.0 * u * t) + (p3 - p2) * (3.0 * t * t))
            .normalize_or(Vec3::Y)
    };
    let ring_start = positions.len() as u32;
    // A frame carried along the curve without twisting.
    let mut normal = tangent(0.0).cross(Vec3::X).normalize_or(Vec3::Y);
    let mut last = tangent(0.0);
    for ring in 0..=TUSK_RINGS {
        let t = ring as f32 / TUSK_RINGS as f32;
        let along = tangent(t);
        let turn = Quat::from_rotation_arc(last, along);
        normal = (turn * normal).normalize_or(Vec3::Y);
        last = along;
        let binormal = along.cross(normal).normalize_or(Vec3::X);
        let taper = ((t - 0.3) / 0.7).clamp(0.0, 1.0);
        let r = radius * (1.0 - 0.82 * taper.powf(1.4));
        let centre = point(t);
        for corner in 0..=TUSK_SIDES {
            let angle = corner as f32 / TUSK_SIDES as f32 * std::f32::consts::TAU;
            positions.push(centre + (normal * angle.cos() + binormal * angle.sin()) * r);
            uvs.push(Vec2::new(corner as f32 / TUSK_SIDES as f32, t));
        }
    }
    let row = (TUSK_SIDES + 1) as u32;
    for ring in 0..TUSK_RINGS as u32 {
        for corner in 0..TUSK_SIDES as u32 {
            let a = ring_start + ring * row + corner;
            let b = a + 1;
            let c = a + row;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    let tip = positions.len() as u32;
    positions.push(p3 + tangent(1.0) * radius * 0.15);
    uvs.push(Vec2::new(0.5, 1.0));
    let last_ring = ring_start + TUSK_RINGS as u32 * row;
    for corner in 0..TUSK_SIDES as u32 {
        indices.extend_from_slice(&[last_ring + corner, tip, last_ring + corner + 1]);
    }
}

/// The `count` vertices of the face nearest `at` and no higher, which on a tusk's base are
/// the lower lip's.
fn lower_lip_under(pack: &BodyPack, deformed: &[Vec3], at: Vec3, count: usize) -> Vec<u32> {
    let mut near: Vec<(f32, u32)> = Vec::new();
    for (quad, &region) in pack.mesh.quads.iter().zip(&pack.mesh.face_regions) {
        if region != BodyRegion::Face {
            continue;
        }
        for &vertex in quad {
            if let Some(p) = deformed.get(vertex as usize)
                && p.y <= at.y + 0.001
            {
                near.push((p.distance_squared(at), vertex));
            }
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    near.dedup_by_key(|(_, vertex)| *vertex);
    near.into_iter()
        .take(count)
        .map(|(_, vertex)| vertex)
        .collect()
}

/// How far forward the skin of the face reaches within `reach` of `at`, across and up:
/// the front of the lips in front of a tooth.
fn lip_front(pack: &BodyPack, deformed: &[Vec3], at: Vec3, reach: f32) -> f32 {
    let mut front = f32::NEG_INFINITY;
    for (quad, &region) in pack.mesh.quads.iter().zip(&pack.mesh.face_regions) {
        if region != BodyRegion::Face {
            continue;
        }
        for &vertex in quad {
            if let Some(p) = deformed.get(vertex as usize)
                && (p.x - at.x).abs() < reach
                && (p.y - at.y).abs() < reach
            {
                front = front.max(p.z);
            }
        }
    }
    front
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

/// Move the surface by a signed field authored in the bind pose. Transform
/// the displacement by the same local stretch and height as the skin.
fn contour(
    pack: &BodyPack,
    spec: &CharacterSpec,
    reshape: Option<&crate::reshape::Reshape>,
    scale: f32,
    positions: &mut [Vec3],
) {
    for slider in pack
        .sliders
        .iter()
        .filter(|s| s.rule == SliderRule::Contour)
    {
        let amount = pack.slider_value(slider, spec);
        if amount.abs() <= 1e-5 || spec.sculpt_overrides.contains_key(&slider.name) {
            continue;
        }
        let Some(target) = pack.morphs.iter().find(|m| m.name == slider.name) else {
            continue;
        };
        for &delta in &target.deltas {
            if let Some(p) = positions.get_mut(delta.vertex as usize) {
                let d = target.decode_delta(delta);
                *p += reshape.map_or(d, |r| r.delta(delta.vertex, d)) * (scale * amount);
            }
        }
    }
}

/// The weight of each identity target: the pack's own sliders, the library's controls
/// on a pack with [`PackAbility::FigureShapes`], and the targets `spec` names directly.
fn resolve_identity_weights(pack: &BodyPack, spec: &CharacterSpec) -> BTreeMap<String, f32> {
    let mut map = BTreeMap::new();

    // 0. Pack-declared open-schema sliders (`pack.sliders` + `spec.sliders`).
    for slider in &pack.sliders {
        let val = pack.slider_value(slider, spec);
        match &slider.rule {
            SliderRule::Facial { .. } => {
                if val.abs() > 1e-5 {
                    map.insert(slider.name.clone(), val);
                }
            }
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
            // The reshaper and the skin bake read their own controls.
            SliderRule::Reshape { .. } | SliderRule::Complexion | SliderRule::Contour => {}
        }
    }

    // 1 to 3. The library's own controls, on the targets a pack with its figure carries.
    if pack.has(PackAbility::FigureShapes) {
        human_identity_weights(&mut map, spec);
    }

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

/// The weights the library's own controls give the targets its human packs carry: the
/// synthetic phenotype names, the `MakeHuman` macro cube, the figure, and the regional body
/// and face sculpts.
#[allow(clippy::too_many_lines)]
fn human_identity_weights(map: &mut BTreeMap<String, f32>, spec: &CharacterSpec) {
    let p = &spec.phenotype;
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
    parts: &[AuxSubmeshTemplate],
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
                // A character drawn in its shoes stands on their soles: the lowest of
                // its parts is on the ground, not the foot inside them.
                let min_y = parts
                    .iter()
                    .flat_map(|part| part.quads.iter().flatten())
                    .filter_map(|&vertex| positions.get(vertex as usize))
                    .fold(min_y, |low, at| low.min(at.y));
                for p in positions.iter_mut() {
                    p.y -= min_y;
                }
            }
            1.0
        }
    }
}

/// The skeleton on `deformed`, whose size is `scale` times the pack's own: each landmark's
/// offset, authored at the pack's size, is taken `scale` times. On a reshaped body each
/// bone is where its piece was put, which `reshape` knows and the landmarks only near.
fn fit_skeleton(
    templates: &[BoneTemplate],
    deformed: &[Vec3],
    scale: f32,
    reshape: Option<&Reshape>,
) -> Result<FittedSkeleton, EvalError> {
    let mut world_heads = Vec::with_capacity(templates.len());
    let mut world_tails = Vec::with_capacity(templates.len());
    let mut world_rots = Vec::with_capacity(templates.len());
    for (idx, bone) in templates.iter().enumerate() {
        if let Some(p) = bone.parent
            && usize::from(p) >= idx
        {
            return Err(EvalError::InvalidCanonicalMesh(format!(
                "bone {idx} ({}) has invalid or non-topological parent {p}",
                bone.name
            )));
        }
        let (head, tail) = reshape.map_or((Vec3::ZERO, Vec3::ZERO), |reshape| reshape.fix(idx));
        world_heads.push(bone.head.evaluate_scaled(deformed, scale) + head * scale);
        world_tails.push(bone.tail.evaluate_scaled(deformed, scale) + tail * scale);
        let rot = if bone.world_bind_rotation.is_finite()
            && bone.world_bind_rotation.length_squared() > 1e-6
        {
            bone.world_bind_rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        world_rots.push(rot);
    }

    let mut bones = Vec::with_capacity(templates.len());
    for (idx, tpl) in templates.iter().enumerate() {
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

fn fit_sockets(
    pack: &BodyPack,
    deformed: &[Vec3],
    skeleton: &FittedSkeleton,
    scale: f32,
) -> SocketTable {
    let mut sockets = BTreeMap::new();
    let mut named = BTreeMap::new();
    for tpl in &pack.sockets {
        let Some(parent_bone) = skeleton.bones.get(tpl.parent_bone as usize) else {
            continue;
        };
        let origin = tpl.origin.evaluate_scaled(deformed, scale);
        let fwd_target = tpl.frame.forward_target.evaluate_scaled(deformed, scale);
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

/// Marks the vertices that lie on a UV seam and so carry a UV that belongs to no island,
/// for a pack without `face_uvs`.
///
/// Such a pack keeps one UV per vertex. A vertex on a seam has one per side, and the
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

/// New UVs for the corners of a face that reaches across a UV seam, or `None` if it does
/// not, for a pack that keeps one UV per vertex.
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
    use crate::{build_synthetic_pack, ensure_hero_rig};

    #[test]
    fn the_skin_grid_finds_the_nearest_vertex_past_a_nearer_shell() {
        // The first vertex found is a cell out on the diagonal, 10 cm away; the nearest is
        // three cells out along x, 6 cm away.
        let positions = [Vec3::splat(0.059), Vec3::new(-0.061, 0.0, 0.0)];
        let grid = SkinGrid::new(&positions, 0..2);
        assert_eq!(grid.nearest(Vec3::ZERO), Some(1));
    }

    #[test]
    fn the_skin_grid_agrees_with_a_scan_of_every_vertex() {
        let mut state = 0x9e37_79b9_u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state as f32 / u32::MAX as f32) * 0.6 - 0.3
        };
        let positions: Vec<Vec3> = (0..400)
            .map(|_| Vec3::new(next(), next(), next()))
            .collect();
        let grid = SkinGrid::new(&positions, 0..positions.len());
        for _ in 0..500 {
            // Some queries fall outside the cloud, past the shells the grid searches.
            let here = Vec3::new(next(), next(), next()) * 2.5;
            let scan = (0..positions.len())
                .min_by(|&a, &b| {
                    positions[a]
                        .distance_squared(here)
                        .total_cmp(&positions[b].distance_squared(here))
                })
                .expect("vertices");
            let found = grid.nearest(here).expect("vertices");
            assert!(
                (positions[found].distance(here) - positions[scan].distance(here)).abs() < 1e-6,
                "{here:?}: grid {found}, scan {scan}"
            );
        }
    }

    /// The synthetic pack with an auxiliary part made of the faces `jawOpen` moves.
    fn pack_with_a_jaw_part() -> BodyPack {
        let mut pack = build_synthetic_pack();
        let jaw = pack
            .morphs
            .iter()
            .find(|m| m.name == "jawOpen")
            .expect("the synthetic pack has jawOpen");
        let moved: std::collections::HashSet<u32> = jaw.deltas.iter().map(|d| d.vertex).collect();
        let quads: Vec<[u32; 4]> = pack
            .mesh
            .quads
            .iter()
            .copied()
            .filter(|q| q.iter().all(|v| moved.contains(v)))
            .collect();
        assert!(!quads.is_empty(), "jawOpen moves whole faces");
        let mut part = AuxSubmeshTemplate::simple("chin_part", "anatomy:test", quads);
        part.morph_policy = AuxMorphPolicy::PackMatched;
        pack.aux_submeshes.push(part);
        pack
    }

    fn largest(deltas: &[Vec3]) -> f32 {
        deltas.iter().map(|d| d.length()).fold(0.0, f32::max)
    }

    #[test]
    fn a_baked_expression_takes_the_same_share_off_the_parts_as_off_the_body() {
        let pack = pack_with_a_jaw_part();
        let plain = CharacterSpec::default();
        let mut resting = plain.clone();
        resting.sculpt_overrides.insert("jawOpen".into(), 0.3);
        let a = generate_character(&pack, &plain, BodyRegionMask::NONE).expect("bakes");
        let b = generate_character(&pack, &resting, BodyRegionMask::NONE).expect("bakes");
        let body = largest(&moved_by(&b.body_mesh, "jawOpen"))
            / largest(&moved_by(&a.body_mesh, "jawOpen"));
        let part_of = |ch: &GeneratedCharacter| {
            let part = ch
                .aux_meshes
                .iter()
                .find(|m| m.name == "chin_part")
                .expect("the part");
            largest(&moved_by(part, "jawOpen"))
        };
        let part = part_of(&b) / part_of(&a);
        assert!((body - 0.7).abs() < 0.01, "the body's jaw plays {body}");
        assert!((part - 0.7).abs() < 0.01, "the part's jaw plays {part}");
    }

    #[test]
    fn a_hero_rig_bakes_as_the_pack_upgraded_beforehand_bakes() {
        let pack = build_synthetic_pack();
        let mut upgraded = pack.clone();
        ensure_hero_rig(&mut upgraded);
        let spec = CharacterSpec {
            rig: RigProfile::HeroRig,
            ..Default::default()
        };
        let a = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("bakes");
        let b = generate_character(&upgraded, &spec, BodyRegionMask::NONE).expect("bakes");
        assert!(a.skeleton.bones.len() > pack.bones.len());
        assert_eq!(a.skeleton.bones.len(), b.skeleton.bones.len());
        for (x, y) in a.skeleton.bones.iter().zip(&b.skeleton.bones) {
            assert_eq!(x.name, y.name);
            assert_eq!(x.world_position, y.world_position);
        }
        assert_eq!(a.body_mesh.joint_indices, b.body_mesh.joint_indices);
        assert_eq!(a.body_mesh.joint_weights, b.body_mesh.joint_weights);
        assert_eq!(a.body_mesh.positions, b.body_mesh.positions);
        let eye_bones = |ch: &GeneratedCharacter| ch.eyes.as_ref().map(|e| [e[0].bone, e[1].bone]);
        assert_eq!(eye_bones(&a), eye_bones(&b));
    }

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
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("no canonical.bodypack: run `ashlar-people-packer` to make one");
                None
            }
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
    fn hero_rig_adds_twist_and_eye_bones_on_canonical_pack() {
        let Some(pack) = canonical_pack() else {
            return;
        };
        let spec = CharacterSpec {
            rig: RigProfile::HeroRig,
            ..Default::default()
        };
        let ch = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("hero rig bakes");
        // A jaw is kept when the pack has one and never added.
        assert_eq!(
            ch.skeleton.find_role(&BoneRole::Jaw).is_some(),
            pack.bone_by_role(&BoneRole::Jaw).is_some()
        );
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
    fn a_surface_contour_leaves_joint_landmarks_in_place() {
        use crate::{MorphTargetDef, SliderDef};
        let mut pack = crate::build_synthetic_pack();
        let mut spec = CharacterSpec::default();
        let neutral = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("neutral");
        // Move all vertices in X so even an anchor deep inside the mesh
        // would move if it were solved from the sculpted positions.
        let field = vec![Vec3::X * 0.016; pack.mesh.positions.len()];
        pack.sliders.push(SliderDef {
            name: "surface".into(),
            min: -1.,
            max: 1.,
            default: 0.,
            rule: SliderRule::Contour,
        });
        assert!(pack.validate().is_err());
        pack.morphs.push(MorphTargetDef::from_dense(
            "surface",
            MorphCategory::Identity,
            &field,
            1e-6,
        ));
        pack.validate().expect("contour with a target");
        for amount in [-0.5, 0., 0.5] {
            spec.sliders.insert("surface".into(), amount);
            let changed = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("surface");
            for (a, b) in neutral.skeleton.bones.iter().zip(&changed.skeleton.bones) {
                assert_eq!(a.inverse_bind_matrix, b.inverse_bind_matrix);
            }
            let dx = changed.body_mesh.positions[0].x - neutral.body_mesh.positions[0].x;
            if amount == 0. {
                assert_eq!(dx, 0.);
            } else {
                assert!(dx * amount > 0.001);
            }
        }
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
