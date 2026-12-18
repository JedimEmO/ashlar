//! Pure-Rust position-based Verlet cloth simulation for flowing cloaks, capes, tunic
//! skirts, waist tabards, and hanging fabric panels.
//!
//! Designed to run both offline (for deterministic look-dev draping & glTF
//! baking) and every frame in real time inside `ashlar-people-bevy` with animated
//! body capsule collision.

use std::collections::HashMap;

use ashlar_people::BakedMesh;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

/// Physical fabric dynamics profile for simulated cloth panels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClothSimParams {
    /// Multiplier on standard gravity (`-9.81 m/s²`).
    pub gravity_scale: f32,
    /// Structural edge-length constraint stiffness in `(0, 1]`.
    pub stretch_stiffness: f32,
    /// Dihedral / 2-hop bending stiffness in `[0, 1]` (higher = broader folds).
    pub bend_stiffness: f32,
    /// Per-substep aerodynamic velocity damping in `[0, 0.25]`.
    pub damping: f32,
    /// Multiplier on ambient breeze & turbulence acceleration.
    pub wind_sensitivity: f32,
    /// Maximum allowed drift from the skinned target pose in metres (0 = unlimited).
    pub max_tether_m: f32,
    /// Extra radial padding outside body collision capsules in metres.
    pub collision_margin_m: f32,
    /// Integration substeps per simulation frame.
    pub substeps: u32,
}

impl Default for ClothSimParams {
    fn default() -> Self {
        Self::linen()
    }
}

impl ClothSimParams {
    /// Crisp medium-weight woven linen (tunic skirts, sashes).
    pub const fn linen() -> Self {
        Self {
            gravity_scale: 0.95,
            stretch_stiffness: 0.92,
            bend_stiffness: 0.22,
            damping: 0.045,
            wind_sensitivity: 0.85,
            max_tether_m: 0.16,
            collision_margin_m: 0.012,
            substeps: 4,
        }
    }

    /// Heavy woollen adventurer cloak or mantle (broad stately folds, steady sway).
    pub const fn cloak() -> Self {
        Self {
            gravity_scale: 1.0,
            stretch_stiffness: 0.94,
            bend_stiffness: 0.30,
            damping: 0.038,
            wind_sensitivity: 1.15,
            max_tether_m: 0.45,
            collision_margin_m: 0.018,
            substeps: 4,
        }
    }

    /// Padded quilted gambeson skirt / tassets (stiffer, holds structured silhouette).
    pub const fn gambeson() -> Self {
        Self {
            gravity_scale: 0.85,
            stretch_stiffness: 0.95,
            bend_stiffness: 0.48,
            damping: 0.06,
            wind_sensitivity: 0.45,
            max_tether_m: 0.09,
            collision_margin_m: 0.014,
            substeps: 4,
        }
    }

    /// Lightweight silk or noble mantle fabric (lively flutter & fine ripples).
    pub const fn silk() -> Self {
        Self {
            gravity_scale: 0.78,
            stretch_stiffness: 0.90,
            bend_stiffness: 0.14,
            damping: 0.032,
            wind_sensitivity: 1.35,
            max_tether_m: 0.48,
            collision_margin_m: 0.016,
            substeps: 4,
        }
    }
}

/// Pairwise distance constraint between two cloth vertices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DistanceConstraint {
    /// First vertex index.
    pub a: u32,
    /// Second vertex index.
    pub b: u32,
    /// Target rest distance in metres.
    pub rest_len: f32,
    /// Share of the error each projection removes, in `(0, 1]`.
    pub stiffness: f32,
}

/// World/character-space capsule collider updated each frame from animated bones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldCapsule {
    /// Capsule segment start in character-local space.
    pub start: Vec3,
    /// Capsule segment end in character-local space.
    pub end: Vec3,
    /// Capsule radius in metres.
    pub radius: f32,
}

impl WorldCapsule {
    fn closest(&self, point: Vec3) -> Vec3 {
        let seg = self.end - self.start;
        let len_sq = seg.length_squared();
        let t = if len_sq > 1e-8 {
            ((point - self.start).dot(seg) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.start + seg * t
    }

    fn project(&self, point: Vec3, margin: f32, target: Vec3, pin: f32) -> Vec3 {
        let closest = self.closest(point);
        let diff = point - closest;
        let min_r = self.radius + margin;
        let dist_sq = diff.length_squared();
        if dist_sq < min_r * min_r {
            let dir = if dist_sq > 1e-10 {
                diff / dist_sq.sqrt()
            } else {
                Vec3::NEG_Z
            };
            // A fitted waistband can lie inside the rounded end of a proxy. Ease
            // contact to the skinned seam there, preserving full contact at free hems.
            let radius = if pin > 0. {
                let fitted = target.distance(self.closest(target));
                min_r - (min_r - fitted).max(0.) * (1. - (1. - pin).powi(3))
            } else {
                min_r
            };
            closest + dir * radius.max(dist_sq.sqrt())
        } else {
            point
        }
    }
}

/// Immutable simulation topology & binding metadata attached to a cloth-enabled mesh.
#[derive(Clone, Debug)]
pub struct ClothSimData {
    /// Name of the mesh in [`crate::EquippedCharacter::skinned_equipment`] this data drives.
    pub mesh_name: String,
    /// The front seam is sewn and the back has no vent. This panel
    /// spans both legs, unlike a pair of open coat tails.
    pub closed_skirt: bool,
    /// Bind-pose vertex positions (for CPU skinning of pinned/tethered targets).
    pub rest_positions: Vec<Vec3>,
    /// Up to 4 skeleton bone indices per vertex.
    pub joint_indices: Vec<[u16; 4]>,
    /// Normalized 4-bone skinning weights per vertex.
    pub joint_weights: Vec<[f32; 4]>,
    /// Triangle indices (for live smooth normal recomputation).
    pub indices: Vec<u32>,
    /// Per-vertex pin factor: `1.0` = rigidly locked to skinned body, `0.0` = free cloth.
    pub pin_weights: Vec<f32>,
    /// Structural (edge) + bending (2-hop opposite vertex) constraints.
    pub constraints: Vec<DistanceConstraint>,
    /// Coincident UV-seam vertex pairs `(canonical_leader, seam_duplicate)` stitched
    /// together each substep so cloth panels never tear open along texture seams.
    pub seam_pairs: Vec<(u32, u32)>,
    /// Fabric simulation parameters.
    pub params: ClothSimParams,
}

impl ClothSimData {
    /// Build structural + bending constraints automatically from any indexed triangle [`BakedMesh`].
    pub fn from_mesh(mesh: &BakedMesh, pin_weights: Vec<f32>, params: ClothSimParams) -> Self {
        let v_count = mesh.positions.len();
        let mut pins = pin_weights;
        pins.resize(v_count, 1.0);

        // Weld the two sides of each UV seam: vertices within 0.1 mm of each other with the
        // same normal and different UVs. Coincident vertices with the same UV are a cut the
        // garment left open on purpose (a vent), and ones facing apart are two layers.
        let mut cells: HashMap<[i32; 3], Vec<u32>> = HashMap::with_capacity(v_count);
        let mut leader_of: Vec<u32> = Vec::with_capacity(v_count);
        let mut seam_pairs: Vec<(u32, u32)> = Vec::new();
        for (i, &p) in mesh.positions.iter().enumerate() {
            let key = [
                (p.x * 10_000.0).round() as i32,
                (p.y * 10_000.0).round() as i32,
                (p.z * 10_000.0).round() as i32,
            ];
            let cell = cells.entry(key).or_default();
            let twin = cell
                .iter()
                .copied()
                .find(|&other| is_uv_seam_twin(mesh, other as usize, i));
            let leader = twin.unwrap_or(i as u32);
            if twin.is_none() {
                cell.push(i as u32);
            }
            leader_of.push(leader);
            if leader != i as u32 {
                // Keep seam twins at the stronger pin weight so neither drifts.
                let merged_pin = pins[leader as usize].max(pins[i]);
                pins[leader as usize] = merged_pin;
                pins[i] = merged_pin;
                seam_pairs.push((leader, i as u32));
            }
        }

        // Track welded edges -> list of opposite third leaders for automatic bending constraints.
        let mut edge_opp: HashMap<(u32, u32), Vec<u32>> =
            HashMap::with_capacity(mesh.indices.len());
        for tri in mesh.indices.as_chunks::<3>().0 {
            let t0 = leader_of[tri[0] as usize];
            let t1 = leader_of[tri[1] as usize];
            let t2 = leader_of[tri[2] as usize];
            let pairs = [(t0, t1, t2), (t1, t2, t0), (t2, t0, t1)];
            for (u, v, opp) in pairs {
                if u == v {
                    continue;
                }
                let key = if u < v { (u, v) } else { (v, u) };
                edge_opp.entry(key).or_default().push(opp);
            }
        }

        let mut constraints = Vec::with_capacity(edge_opp.len() * 2);
        // 1. Structural edge constraints (skip edges where both ends are 100% pinned).
        let mut sorted_edges: Vec<((u32, u32), Vec<u32>)> = edge_opp.into_iter().collect();
        sorted_edges.sort_unstable_by_key(|(k, _)| *k);

        for ((a, b), opps) in &sorted_edges {
            let pa = pins[*a as usize];
            let pb = pins[*b as usize];
            if pa < 0.999 || pb < 0.999 {
                let rest = mesh.positions[*a as usize].distance(mesh.positions[*b as usize]);
                if rest > 1e-5 {
                    constraints.push(DistanceConstraint {
                        a: *a,
                        b: *b,
                        rest_len: rest,
                        stiffness: params.stretch_stiffness,
                    });
                }
            }
            // 2. Bending constraints between opposite vertices of adjacent triangles.
            if params.bend_stiffness > 1e-4 && opps.len() == 2 {
                let o0 = opps[0];
                let o1 = opps[1];
                if o0 != o1 && (pins[o0 as usize] < 0.999 || pins[o1 as usize] < 0.999) {
                    let rest = mesh.positions[o0 as usize].distance(mesh.positions[o1 as usize]);
                    if rest > 1e-5 {
                        constraints.push(DistanceConstraint {
                            a: o0,
                            b: o1,
                            rest_len: rest,
                            stiffness: params.bend_stiffness,
                        });
                    }
                }
            }
        }

        Self {
            mesh_name: mesh.name.clone(),
            closed_skirt: false,
            rest_positions: mesh.positions.clone(),
            joint_indices: mesh.joint_indices.clone(),
            joint_weights: mesh.joint_weights.clone(),
            indices: mesh.indices.clone(),
            pin_weights: pins,
            constraints,
            seam_pairs,
            params,
        }
    }

    /// Evaluate linear-blend skinned target positions from per-bone skinning matrices.
    pub fn compute_skinned_targets(&self, skin_matrices: &[Mat4], out: &mut [Vec3]) {
        for (i, (&rest, (&ji, &jw))) in self
            .rest_positions
            .iter()
            .zip(self.joint_indices.iter().zip(&self.joint_weights))
            .enumerate()
        {
            let mut acc = Vec3::ZERO;
            for k in 0..4 {
                let w = jw[k];
                if w > 1e-6
                    && let Some(m) = skin_matrices.get(ji[k] as usize)
                {
                    acc += m.transform_point3(rest) * w;
                }
            }
            out[i] = acc;
        }
    }
}

/// Whether vertex `b` is the other side of a UV seam through vertex `a`.
fn is_uv_seam_twin(mesh: &BakedMesh, a: usize, b: usize) -> bool {
    let (Some(ua), Some(ub)) = (mesh.uvs.get(a), mesh.uvs.get(b)) else {
        return false;
    };
    let facing = match (mesh.normals.get(a), mesh.normals.get(b)) {
        (Some(na), Some(nb)) => na.dot(*nb) > 0.9,
        _ => true,
    };
    facing && ua.distance(*ub) > 1e-4
}

/// One Gauss-Seidel step of a distance constraint: each end moves `stiffness` of the way
/// to the rest length, shared by inverse mass.
#[allow(clippy::similar_names)]
fn project_distance(
    pa: Vec3,
    pb: Vec3,
    inv_ma: f32,
    inv_mb: f32,
    c: &DistanceConstraint,
) -> (Vec3, Vec3) {
    let w_sum = inv_ma + inv_mb;
    let delta = pb - pa;
    let dist = delta.length();
    if w_sum <= 1e-6 || dist <= 1e-6 {
        return (pa, pb);
    }
    let diff = (dist - c.rest_len) / dist;
    let corr = delta * (diff * c.stiffness / w_sum);
    (pa + corr * inv_ma, pb - corr * inv_mb)
}

/// Mutable per-instance runtime state for a simulated cloth mesh.
#[derive(Clone, Debug)]
pub struct ClothSimState {
    /// Current simulated vertex positions in character-local space.
    pub positions: Vec<Vec3>,
    /// Previous-substep vertex positions (for Verlet velocity).
    pub prev_positions: Vec<Vec3>,
    /// Scratch buffer for skinned target positions.
    pub targets: Vec<Vec3>,
    /// Scratch buffer for recomputed smooth vertex normals.
    pub normals: Vec<Vec3>,
    /// Elapsed simulation time in seconds (drives organic wind waves).
    pub time: f32,
    previous_targets: Vec<Vec3>,
    previous_capsules: Vec<WorldCapsule>,
    substep_targets: Vec<Vec3>,
    substep_capsules: Vec<WorldCapsule>,
    previous_dt: f32,
}

impl ClothSimState {
    /// Initialize simulation state directly from bind-pose rest positions.
    pub fn new(data: &ClothSimData) -> Self {
        let n = data.rest_positions.len();
        Self {
            positions: data.rest_positions.clone(),
            prev_positions: data.rest_positions.clone(),
            targets: data.rest_positions.clone(),
            normals: vec![Vec3::Y; n],
            time: 0.0,
            previous_targets: data.rest_positions.clone(),
            previous_capsules: Vec::new(),
            substep_targets: data.rest_positions.clone(),
            substep_capsules: Vec::new(),
            previous_dt: 0.0,
        }
    }

    /// Place the cloth at an already posed guide and discard its motion history.
    pub fn reset_to_pose(&mut self, targets: &[Vec3]) {
        self.positions.copy_from_slice(targets);
        self.prev_positions.copy_from_slice(targets);
        self.previous_targets.copy_from_slice(targets);
        self.previous_capsules.clear();
        self.substep_capsules.clear();
        self.previous_dt = 0.0;
        self.time = 0.0;
    }

    /// Advance the cloth simulation by `dt` seconds against animated `skinned_targets`
    /// and body `colliders`.
    #[allow(clippy::too_many_lines, clippy::similar_names)]
    pub fn step(
        &mut self,
        data: &ClothSimData,
        skinned_targets: &[Vec3],
        colliders: &[WorldCapsule],
        wind: Vec3,
        dt: f32,
    ) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        // The material parameters are calibrated at 60 Hz. Keep the physics cadence
        // near that reference even when the renderer delivers alternating frame lengths.
        let reference_dt = 1.0 / (60.0 * data.params.substeps.max(1) as f32);
        let elapsed = dt.min(1.0 / 12.0);
        let substeps = (elapsed / reference_dt).round().max(1.0) as u32;
        let sub_dt = elapsed / substeps as f32;
        let sub_dt2 = sub_dt * sub_dt;
        let damp = (1.0 - data.params.damping)
            .clamp(0.75, 0.995)
            .powf(sub_dt / reference_dt);
        if self.previous_capsules.len() != colliders.len() {
            self.previous_capsules = colliders.to_vec();
            self.substep_capsules = colliders.to_vec();
        }
        let grav = Vec3::new(0.0, -9.81 * data.params.gravity_scale, 0.0);
        let margin = data.params.collision_margin_m;
        let max_tether = data.params.max_tether_m;

        for tick in 1..=substeps {
            let fraction = tick as f32 / substeps as f32;
            for ((out, last), &current) in self
                .substep_targets
                .iter_mut()
                .zip(&self.previous_targets)
                .zip(skinned_targets)
            {
                *out = last.lerp(current, fraction);
            }
            for ((out, last), current) in self
                .substep_capsules
                .iter_mut()
                .zip(&self.previous_capsules)
                .zip(colliders)
            {
                out.start = last.start.lerp(current.start, fraction);
                out.end = last.end.lerp(current.end, fraction);
                out.radius = last.radius + (current.radius - last.radius) * fraction;
            }
            let velocity_scale = if self.previous_dt > 0.0 {
                sub_dt / self.previous_dt
            } else {
                1.0
            };
            self.previous_dt = sub_dt;
            self.time += sub_dt;
            let t = self.time;

            // 1. Verlet prediction with gravity + traveling aerodynamic gusts.
            for (i, (pos, prev)) in self
                .positions
                .iter_mut()
                .zip(self.prev_positions.iter_mut())
                .enumerate()
            {
                let pin = data.pin_weights[i];
                let target = self.substep_targets[i];
                if pin >= 0.999 {
                    *pos = target;
                    *prev = target;
                    continue;
                }

                let vel = (*pos - *prev) * (damp * velocity_scale);
                *prev = *pos;

                // Spatially varying breeze wave so cloth ripples naturally rather than swinging rigidly.
                let wave_a = (t * 3.1 + pos.y * 5.2 + pos.x * 4.1).sin();
                let wave_b = (t * 5.3 - pos.y * 7.8 + pos.z * 5.4).cos();
                let gust_scale = 0.72 + 0.36 * wave_a + 0.18 * wave_b;
                let cross_flutter = Vec3::new(
                    0.28 * wave_b * wind.length(),
                    0.10 * wave_a * wind.length(),
                    0.18 * wave_a * wind.length(),
                );
                let wind_acc = (wind * gust_scale + cross_flutter) * data.params.wind_sensitivity;

                *pos += vel + (grav + wind_acc) * sub_dt2;
            }

            // 2. Gauss-Seidel distance + bending constraint projection (2 passes).
            for _ in 0..2 {
                for c in &data.constraints {
                    let ia = c.a as usize;
                    let ib = c.b as usize;
                    let inv_ma = (1.0 - data.pin_weights[ia]).max(0.0);
                    let inv_mb = (1.0 - data.pin_weights[ib]).max(0.0);
                    let w_sum = inv_ma + inv_mb;
                    if w_sum <= 1e-6 {
                        continue;
                    }
                    let (pa, pb) =
                        project_distance(self.positions[ia], self.positions[ib], inv_ma, inv_mb, c);
                    self.positions[ia] = pa;
                    self.positions[ib] = pb;
                }
            }

            // 3. Soft pin tether + max-drift guard + animated body capsule collision.
            for (i, pos) in self.positions.iter_mut().enumerate() {
                let pin = data.pin_weights[i];
                let target = self.substep_targets[i];
                if pin >= 0.999 {
                    *pos = target;
                    continue;
                }
                if pin > 1e-4 {
                    // Gently pull transitional waist/shoulder vertices toward skinned guide.
                    *pos = pos.lerp(target, (pin * pin * 0.35).clamp(0.0, 0.85));
                }
                if max_tether > 1e-4 {
                    let free = 1.0 - pin;
                    let limit = max_tether * free.max(0.08);
                    let off = *pos - target;
                    let d2 = off.length_squared();
                    if d2 > limit * limit {
                        *pos = target + off * (limit / d2.sqrt());
                    }
                }
                for cap in &self.substep_capsules {
                    let projected = cap.project(*pos, margin, target, pin);
                    let correction = projected - *pos;
                    if correction.length_squared() > 1e-12 {
                        // A collision correction is displacement, not launch velocity.
                        // Keep only the tangential component of the incoming motion.
                        let normal = correction.normalize();
                        let inward = (*pos - self.prev_positions[i]).dot(normal).min(0.0);
                        self.prev_positions[i] += correction + normal * inward;
                    }
                    *pos = projected;
                }
            }

            // 3b. Stitch UV-seam duplicates to their welded leaders so seams never tear open.
            for &(leader, dup) in &data.seam_pairs {
                self.positions[dup as usize] = self.positions[leader as usize];
                self.prev_positions[dup as usize] = self.prev_positions[leader as usize];
            }
        }

        self.previous_targets.copy_from_slice(skinned_targets);
        self.previous_capsules.copy_from_slice(colliders);

        // 4. Recompute smooth area-weighted normals so light glides across live cloth folds.
        recompute_smooth_normals_into(&self.positions, &data.indices, &mut self.normals);
    }

    /// Run `frames` offline settle steps (e.g. for deterministic look-dev draping)
    /// against rest-pose targets and colliders.
    pub fn settle_offline(
        &mut self,
        data: &ClothSimData,
        colliders: &[WorldCapsule],
        wind: Vec3,
        frames: usize,
    ) {
        let targets = data.rest_positions.clone();
        for _ in 0..frames {
            self.step(data, &targets, colliders, wind, 1.0 / 60.0);
        }
    }
}

/// Fast allocation-free smooth normal recomputation for live simulated cloth meshes.
pub fn recompute_smooth_normals_into(positions: &[Vec3], indices: &[u32], out: &mut [Vec3]) {
    out.fill(Vec3::ZERO);
    for tri in indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let n = (positions[i1] - positions[i0]).cross(positions[i2] - positions[i0]);
        out[i0] += n;
        out[i1] += n;
        out[i2] += n;
    }
    for n in out.iter_mut() {
        *n = if n.length_squared() > 1e-12 {
            n.normalize()
        } else {
            Vec3::Y
        };
    }
}

/// Bone-attached capsule collider stored in its parent bone's bind-local space,
/// transformed every frame from animated skeleton matrices for zero-clipping
/// cloth collision during Idle, Walk, and combat animations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClothBoneCollider {
    /// Skeleton bone index driving this capsule.
    pub bone: u16,
    /// Capsule start point in bind-pose character space.
    pub bind_start: Vec3,
    /// Capsule end point in bind-pose character space.
    pub bind_end: Vec3,
    /// Capsule radius in metres (includes clothing/armour clearance).
    pub radius: f32,
}

impl ClothBoneCollider {
    /// Transform this collider into current animated character space using
    /// `skin_matrices[bone] = model_mat[bone] * inverse_bind[bone]`.
    #[inline]
    pub fn to_world(&self, skin_matrices: &[Mat4]) -> WorldCapsule {
        if let Some(m) = skin_matrices.get(self.bone as usize) {
            WorldCapsule {
                start: m.transform_point3(self.bind_start),
                end: m.transform_point3(self.bind_end),
                radius: self.radius,
            }
        } else {
            WorldCapsule {
                start: self.bind_start,
                end: self.bind_end,
                radius: self.radius,
            }
        }
    }
}

/// Evaluate all [`ClothBoneCollider`]s in rest pose (identity skin matrices).
pub fn rest_cloth_capsules(colliders: &[ClothBoneCollider]) -> Vec<WorldCapsule> {
    colliders
        .iter()
        .map(|c| WorldCapsule {
            start: c.bind_start,
            end: c.bind_end,
            radius: c.radius,
        })
        .collect()
}

/// Evaluate all [`ClothBoneCollider`]s in an animated pose from per-bone skinning matrices.
pub fn posed_cloth_capsules(
    colliders: &[ClothBoneCollider],
    skin_matrices: &[Mat4],
) -> Vec<WorldCapsule> {
    colliders
        .iter()
        .map(|c| c.to_world(skin_matrices))
        .collect()
}

/// Build rest-pose [`WorldCapsule`] colliders from a character's fitted body
/// colliders, expanding torso/pelvis/thighs cleanly to account for under-clothing
/// layers and adding a lateral pelvis hip-bridge so skirts never collapse inward.
pub fn rest_pose_capsules(colliders: &[ashlar_people::BodyCollider]) -> Vec<WorldCapsule> {
    let mut out: Vec<WorldCapsule> = colliders
        .iter()
        .map(|c| {
            let boost = if c.name.contains("torso")
                || c.name.contains("chest")
                || c.name.contains("spine")
                || c.name.contains("pelvis")
                || c.name.contains("hip")
            {
                0.032
            } else if c.name.contains("thigh") || c.name.contains("upperleg") {
                0.024
            } else {
                0.014
            };
            WorldCapsule {
                start: c.start,
                end: c.end,
                radius: c.radius + boost,
            }
        })
        .collect();

    // Add a lateral pelvis bridge capsule connecting left & right thigh roots so
    // front/back skirts and tabards drape smoothly over the hips with zero leg poke-through.
    let mut thigh_l = None;
    let mut thigh_r = None;
    for c in colliders {
        if c.name.contains("thigh_l") || c.name.contains("upperleg_l") {
            thigh_l = Some(c);
        } else if c.name.contains("thigh_r") || c.name.contains("upperleg_r") {
            thigh_r = Some(c);
        }
    }
    if let (Some(tl), Some(tr)) = (thigh_l, thigh_r) {
        let r = tl.radius.max(tr.radius) + 0.036;
        out.push(WorldCapsule {
            start: tl.start + Vec3::new(0.0, 0.03, 0.0),
            end: tr.start + Vec3::new(0.0, 0.03, 0.0),
            radius: r,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar_people::{MaterialBinding, PbrFallback};
    use glam::{Vec2, Vec4};

    #[test]
    fn a_projection_removes_the_stiffness_share_of_the_error() {
        let c = DistanceConstraint {
            a: 0,
            b: 1,
            rest_len: 1.0,
            stiffness: ClothSimParams::default().bend_stiffness,
        };
        let (pa, pb) = project_distance(Vec3::ZERO, Vec3::new(1.1, 0.0, 0.0), 1.0, 1.0, &c);
        let moved = c.stiffness * 0.1 / 2.0;
        assert!((pa.x - moved).abs() < 1e-6, "a moved {}", pa.x);
        assert!((1.1 - pb.x - moved).abs() < 1e-6, "b moved {}", 1.1 - pb.x);
    }

    /// Two triangles side by side whose shared edge is duplicated: the duplicates have the
    /// same positions, and the UV and normal the case asks for.
    fn split_strip(second_uv: Vec2, second_normal: Vec3) -> BakedMesh {
        let positions = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
        ];
        let first = Vec2::new(1.0, 0.0);
        BakedMesh {
            name: "strip".into(),
            normals: vec![
                Vec3::Z,
                Vec3::Z,
                Vec3::Z,
                second_normal,
                second_normal,
                Vec3::Z,
            ],
            tangents: vec![Vec4::X; 6],
            uvs: vec![
                first,
                first + Vec2::Y,
                Vec2::ZERO,
                second_uv,
                second_uv + Vec2::Y,
                Vec2::ONE,
            ],
            indices: vec![0, 1, 2, 3, 5, 4],
            joint_indices: vec![[0; 4]; 6],
            joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; 6],
            morph_targets: Vec::new(),
            material: MaterialBinding::new("cloth:linen", PbrFallback::default()),
            positions,
            colors: Vec::new(),
        }
    }

    #[test]
    fn only_uv_seams_are_welded() {
        let free = vec![0.0; 6];
        let params = ClothSimParams::default();
        let seam = ClothSimData::from_mesh(&split_strip(Vec2::ZERO, Vec3::Z), free.clone(), params);
        assert_eq!(seam.seam_pairs, vec![(0, 3), (1, 4)]);
        let vent = ClothSimData::from_mesh(
            &split_strip(Vec2::new(1.0, 0.0), Vec3::Z),
            free.clone(),
            params,
        );
        assert!(vent.seam_pairs.is_empty(), "a cut with one UV stays open");
        let layers = ClothSimData::from_mesh(&split_strip(Vec2::ZERO, -Vec3::Z), free, params);
        assert!(
            layers.seam_pairs.is_empty(),
            "two layers facing apart stay apart"
        );
    }
}
