//! Folds for fitted garments.
//!
//! A tailored garment starts as a smooth shell a little outside the body. Worn cloth is
//! never that smooth: it gathers above a belt, creases at the elbow and knee, and drags
//! from the armpit. This pass displaces the shell along its normals by a fold pattern laid
//! out from the skeleton, and leaves cloth flat wherever a belt, armour or another layer
//! lies on top of it, so nothing pokes through.

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

use ashlar_people::{BakedMesh, FittedSkeleton, compute_mikktspace_tangents};
use glam::Vec3;

/// How readily a fabric folds, and how deep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoldStyle {
    /// Depth of the deepest folds in metres at 1.75 m stature.
    pub depth_m: f32,
    /// Distance between neighbouring folds in metres at 1.75 m stature.
    pub spacing_m: f32,
    /// How strongly the cloth gathers into upright pipes at the waist, where 1 suits a
    /// garment cinched by a belt and 0 one that hangs free or is cut to the figure.
    pub waist_gather: f32,
}

impl FoldStyle {
    /// Chooses a style from a material key such as `cloth:linen`, or `None` for materials
    /// that hold their shape.
    #[must_use]
    pub fn for_material(key: &str) -> Option<Self> {
        let (depth_m, spacing_m) = match key {
            "cloth:linen" | "cloth:calico" => (0.0120, 0.034),
            "cloth:satin" | "cloth:silk" => (0.0100, 0.030),
            "cloth:wool" => (0.0110, 0.044),
            "cloth:velvet" => (0.0105, 0.046),
            "cloth:gambeson" => (0.0050, 0.060),
            "cloth:ripstop" => (0.0075, 0.052),
            "cloth:coated" => (0.0060, 0.062),
            _ if key.starts_with("cloth:") => (0.0100, 0.040),
            _ => return None,
        };
        Some(Self {
            depth_m,
            spacing_m,
            waist_gather: 1.0,
        })
    }
}

/// Distance within which another layer counts as lying on the cloth, in metres.
const COVER_REACH_M: f32 = 0.034;
/// Number of vertices over which folds fade out towards an open edge such as a cuff.
const EDGE_FADE_RINGS: u32 = 5;

/// Adds folds to `meshes[target]`, keeping the cloth flat under every mesh in `covers`.
///
/// `covers` holds indices into `meshes` of the pieces worn over the target.
pub fn add_folds(
    meshes: &mut [BakedMesh],
    target: usize,
    covers: &[usize],
    skeleton: &FittedSkeleton,
    style: FoldStyle,
) {
    let cover_points: Vec<Vec3> = covers
        .iter()
        .filter(|&&index| index != target)
        .filter_map(|&index| meshes.get(index))
        .flat_map(|mesh| mesh.positions.iter().copied())
        .collect();
    let Some(mesh) = meshes.get_mut(target) else {
        return;
    };
    if mesh.positions.is_empty() || mesh.joint_indices.len() != mesh.positions.len() {
        return;
    }
    let Some(frame) = BodyFrame::measure(skeleton) else {
        return;
    };
    // The fitted shell is too coarse to hold a crease, so every triangle is split in four.
    subdivide(mesh);

    let weld = Weld::new(&mesh.positions, &mesh.indices);
    let normals = weld.normals(&mesh.positions, &mesh.indices);
    let covered = cover_mask(
        &mesh.positions,
        &normals,
        &weld.group,
        &cover_points,
        frame.scale,
    );
    let covered = weld.smooth(&covered, 3);
    let edge = weld.edge_fade(&mesh.indices, EDGE_FADE_RINGS);
    let limbs = LimbWeights::new(skeleton);

    let depth = style.depth_m * frame.scale;
    for vertex in 0..mesh.positions.len() {
        let group = weld.group[vertex];
        let position = mesh.positions[vertex];
        let share = limbs.shares(mesh.joint_indices[vertex], mesh.joint_weights[vertex]);
        let pattern = frame.pattern(position, share, style);
        let open = 1.0 - covered[group];
        // Cloth bunches up where a belt or strap pinches it, then lies flat underneath.
        let pinch = 1.0 + 2.2 * style.waist_gather * (4.0 * covered[group] * open).min(1.0);
        // Folds only stand out from the shell: a valley that dipped below it could pass
        // through the layer or the skin underneath.
        let amount = (depth * pattern * open * open * pinch * edge[group]).max(0.0);
        mesh.positions[vertex] = position + normals[group] * amount;
    }

    let normals = weld.normals(&mesh.positions, &mesh.indices);
    for (vertex, normal) in mesh.normals.iter_mut().enumerate() {
        *normal = normals[weld.group[vertex]];
    }
    if !mesh.tangents.is_empty() {
        mesh.tangents =
            compute_mikktspace_tangents(&mesh.positions, &mesh.normals, &mesh.uvs, &mesh.indices);
    }
}

/// Splits every triangle into four by adding a vertex at the middle of each edge.
/// The surface keeps its shape; UVs, normals and skin weights are interpolated.
fn subdivide(mesh: &mut BakedMesh) {
    let has_tangents = !mesh.tangents.is_empty();
    let mut midpoints: HashMap<(u32, u32), u32> = HashMap::new();
    let mut indices = Vec::with_capacity(mesh.indices.len() * 4);
    for tri in mesh.indices.clone().as_chunks::<3>().0 {
        let mut mid = [0_u32; 3];
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            mid[k] = *midpoints.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let (i, j) = (a as usize, b as usize);
                mesh.positions
                    .push((mesh.positions[i] + mesh.positions[j]) * 0.5);
                mesh.normals
                    .push((mesh.normals[i] + mesh.normals[j]).normalize_or(mesh.normals[i]));
                mesh.uvs.push((mesh.uvs[i] + mesh.uvs[j]) * 0.5);
                let (joints, weights) = blend_weights(
                    (&mesh.joint_indices[i], &mesh.joint_weights[i]),
                    (&mesh.joint_indices[j], &mesh.joint_weights[j]),
                );
                mesh.joint_indices.push(joints);
                mesh.joint_weights.push(weights);
                (mesh.positions.len() - 1) as u32
            });
        }
        indices.extend([tri[0], mid[0], mid[2]]);
        indices.extend([mid[0], tri[1], mid[1]]);
        indices.extend([mid[2], mid[1], tri[2]]);
        indices.extend([mid[0], mid[1], mid[2]]);
    }
    mesh.indices = indices;
    if has_tangents {
        // Rebuilt after the folds are in; sized here so the mesh stays consistent.
        mesh.tangents.resize(mesh.positions.len(), glam::Vec4::X);
    }
}

/// Averages the skin weights of two vertices and keeps the four strongest bones.
fn blend_weights(a: (&[u16; 4], &[f32; 4]), b: (&[u16; 4], &[f32; 4])) -> ([u16; 4], [f32; 4]) {
    let mut merged: Vec<(u16, f32)> = Vec::with_capacity(8);
    for (joints, weights) in [a, b] {
        for (&joint, &weight) in joints.iter().zip(weights) {
            if weight <= 0.0 {
                continue;
            }
            match merged.iter_mut().find(|(j, _)| *j == joint) {
                Some(entry) => entry.1 += weight,
                None => merged.push((joint, weight)),
            }
        }
    }
    merged.sort_by(|x, y| y.1.total_cmp(&x.1));
    merged.truncate(4);
    let total: f32 = merged.iter().map(|(_, w)| w).sum();
    let mut joints = [merged.first().map_or(0, |m| m.0); 4];
    let mut weights = [0.0; 4];
    for (slot, (joint, weight)) in merged.into_iter().enumerate() {
        joints[slot] = joint;
        weights[slot] = weight / total.max(1e-6);
    }
    (joints, weights)
}

/// Vertices that share a position, treated as one point so a texture seam does not split
/// the surface.
struct Weld {
    /// Group of each vertex.
    group: Vec<usize>,
    /// Neighbouring groups of each group.
    neighbours: Vec<Vec<usize>>,
}

impl Weld {
    fn new(positions: &[Vec3], indices: &[u32]) -> Self {
        let mut ids: HashMap<[i32; 3], usize> = HashMap::new();
        let group: Vec<usize> = positions
            .iter()
            .map(|p| {
                let key = (*p * 20_000.0).round().as_ivec3().to_array();
                let next = ids.len();
                *ids.entry(key).or_insert(next)
            })
            .collect();
        let mut neighbours = vec![Vec::new(); ids.len()];
        for tri in indices.as_chunks::<3>().0 {
            for k in 0..3 {
                let a = group[tri[k] as usize];
                let b = group[tri[(k + 1) % 3] as usize];
                if a != b {
                    if !neighbours[a].contains(&b) {
                        neighbours[a].push(b);
                    }
                    if !neighbours[b].contains(&a) {
                        neighbours[b].push(a);
                    }
                }
            }
        }
        Self { group, neighbours }
    }

    /// Area-weighted unit normal of each group.
    fn normals(&self, positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
        let mut sum = vec![Vec3::ZERO; self.neighbours.len()];
        for tri in indices.as_chunks::<3>().0 {
            let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            let face = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
            for vertex in [a, b, c] {
                sum[self.group[vertex]] += face;
            }
        }
        sum.into_iter().map(Vec3::normalize_or_zero).collect()
    }

    /// Averages a per-vertex value with its neighbours `passes` times, per group.
    fn smooth(&self, values: &[f32], passes: usize) -> Vec<f32> {
        let mut current = vec![0.0_f32; self.neighbours.len()];
        for (vertex, &value) in values.iter().enumerate() {
            let slot = &mut current[self.group[vertex]];
            *slot = slot.max(value);
        }
        for _ in 0..passes {
            let next = self
                .neighbours
                .iter()
                .enumerate()
                .map(|(group, near)| {
                    let total: f32 = near.iter().map(|&n| current[n]).sum();
                    (current[group] + total) / (1.0 + near.len() as f32)
                })
                .collect();
            current = next;
        }
        current
    }

    /// One at the interior, falling to zero at an open edge over `rings` vertices.
    fn edge_fade(&self, indices: &[u32], rings: u32) -> Vec<f32> {
        let mut edge_uses: HashMap<(usize, usize), u32> = HashMap::new();
        for tri in indices.as_chunks::<3>().0 {
            for k in 0..3 {
                let a = self.group[tri[k] as usize];
                let b = self.group[tri[(k + 1) % 3] as usize];
                if a != b {
                    *edge_uses.entry((a.min(b), a.max(b))).or_default() += 1;
                }
            }
        }
        let mut distance = vec![u32::MAX; self.neighbours.len()];
        let mut front: Vec<usize> = Vec::new();
        for (&(a, b), &uses) in &edge_uses {
            if uses == 1 {
                for group in [a, b] {
                    if distance[group] != 0 {
                        distance[group] = 0;
                        front.push(group);
                    }
                }
            }
        }
        for ring in 1..=rings {
            let mut next = Vec::new();
            for &group in &front {
                for &near in &self.neighbours[group] {
                    if distance[near] == u32::MAX {
                        distance[near] = ring;
                        next.push(near);
                    }
                }
            }
            front = next;
        }
        distance
            .into_iter()
            .map(|d| smoothstep(0.0, 1.0, d.min(rings) as f32 / rings as f32))
            .collect()
    }
}

/// One where another layer lies on the cloth, zero elsewhere.
fn cover_mask(
    positions: &[Vec3],
    normals_by_group: &[Vec3],
    vertex_groups: &[usize],
    cover: &[Vec3],
    scale: f32,
) -> Vec<f32> {
    let reach = COVER_REACH_M * scale;
    let cell = |p: Vec3| (p / reach).floor().as_ivec3().to_array();
    let mut grid: HashMap<[i32; 3], Vec<Vec3>> = HashMap::new();
    for &point in cover {
        grid.entry(cell(point)).or_default().push(point);
    }
    positions
        .iter()
        .enumerate()
        .map(|(vertex, &position)| {
            let group = vertex_groups.get(vertex).copied().unwrap_or(vertex);
            let normal = normals_by_group.get(group).copied().unwrap_or(Vec3::ZERO);
            let [cx, cy, cz] = cell(position);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let Some(points) = grid.get(&[cx + dx, cy + dy, cz + dz]) else {
                            continue;
                        };
                        let hit = points.iter().any(|&point| {
                            let offset = point - position;
                            offset.length_squared() < reach * reach
                                && offset.dot(normal) > -0.004 * scale
                        });
                        if hit {
                            return 1.0;
                        }
                    }
                }
            }
            0.0
        })
        .collect()
}

/// How much of a vertex follows the arms, the legs and the trunk.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Share {
    arm: f32,
    leg: f32,
    trunk: f32,
}

/// Which part of the body each bone belongs to.
pub(crate) struct LimbWeights {
    part: Vec<Part>,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Arm,
    Leg,
    Trunk,
}

impl LimbWeights {
    pub(crate) fn new(skeleton: &FittedSkeleton) -> Self {
        use ashlar_people::BoneRole;
        let mut part = Vec::with_capacity(skeleton.bones.len());
        for bone in &skeleton.bones {
            let name = bone.name.as_str();
            let region = match &bone.role {
                Some(
                    BoneRole::UpperArmLeft
                    | BoneRole::UpperArmRight
                    | BoneRole::LowerArmLeft
                    | BoneRole::LowerArmRight
                    | BoneRole::HandLeft
                    | BoneRole::HandRight
                    | BoneRole::Finger { .. },
                ) => Part::Arm,
                Some(
                    BoneRole::ThighLeft
                    | BoneRole::ThighRight
                    | BoneRole::CalfLeft
                    | BoneRole::CalfRight
                    | BoneRole::FootLeft
                    | BoneRole::FootRight
                    | BoneRole::ToeLeft
                    | BoneRole::ToeRight,
                ) => Part::Leg,
                _ if ["upperarm", "lowerarm", "forearm", "hand"]
                    .iter()
                    .any(|p| name.starts_with(p)) =>
                {
                    Part::Arm
                }
                _ if ["thigh", "calf", "shin", "foot", "ball"]
                    .iter()
                    .any(|p| name.starts_with(p)) =>
                {
                    Part::Leg
                }
                // Packs may drive an entire sleeve with twist joints. The
                // fitted skeleton has parents before children.
                _ => bone
                    .parent
                    .and_then(|i| part.get(i as usize).copied())
                    .unwrap_or(Part::Trunk),
            };
            part.push(region);
        }
        Self { part }
    }

    pub(crate) fn arm_share(&self, joints: [u16; 4], weights: [f32; 4]) -> f32 {
        self.shares(joints, weights).arm
    }

    fn shares(&self, joints: [u16; 4], weights: [f32; 4]) -> Share {
        let mut share = Share::default();
        for (joint, weight) in joints.into_iter().zip(weights) {
            match self.part.get(usize::from(joint)) {
                Some(Part::Arm) => share.arm += weight,
                Some(Part::Leg) => share.leg += weight,
                _ => share.trunk += weight,
            }
        }
        let total = (share.arm + share.leg + share.trunk).max(1e-4);
        Share {
            arm: share.arm / total,
            leg: share.leg / total,
            trunk: share.trunk / total,
        }
    }
}

/// A limb as two straight segments.
#[derive(Clone, Copy)]
struct Limb {
    root: Vec3,
    hinge: Vec3,
    tip: Vec3,
}

impl Limb {
    /// Distance along the limb from its root, and the angle around it, for a point.
    fn coordinates(&self, point: Vec3) -> (f32, f32) {
        let upper = self.hinge - self.root;
        let lower = self.tip - self.hinge;
        let upper_len = upper.length().max(1e-4);
        let lower_len = lower.length().max(1e-4);
        let along_upper = (point - self.root).dot(upper) / upper_len;
        let along_lower = (point - self.hinge).dot(lower) / lower_len;
        let (axis, origin, along) = if along_lower > 0.0 {
            (lower / lower_len, self.hinge, upper_len + along_lower)
        } else {
            (upper / upper_len, self.root, along_upper)
        };
        let radial = (point - origin).reject_from_normalized(axis);
        let side = axis.cross(Vec3::Z).normalize_or(Vec3::X);
        let front = side.cross(axis);
        (along, radial.dot(side).atan2(radial.dot(front)))
    }

    fn upper_length(&self) -> f32 {
        self.root.distance(self.hinge)
    }

    fn length(&self) -> f32 {
        self.upper_length() + self.hinge.distance(self.tip)
    }
}

/// Landmarks the fold pattern is laid out from.
struct BodyFrame {
    /// Stature relative to 1.75 m.
    scale: f32,
    arms: [Limb; 2],
    legs: [Limb; 2],
    waist_y: f32,
    spine: Vec3,
}

impl BodyFrame {
    fn measure(skeleton: &FittedSkeleton) -> Option<Self> {
        let at = |names: &[&str]| {
            skeleton
                .bones
                .iter()
                .find(|bone| names.contains(&bone.name.as_str()))
                .map(|bone| bone.world_position)
        };
        let limb = |root: &[&str], hinge: &[&str], tip: &[&str]| {
            Some(Limb {
                root: at(root)?,
                hinge: at(hinge)?,
                tip: at(tip)?,
            })
        };
        let arms = [
            limb(&["upperarm_l"], &["lowerarm_l", "forearm_l"], &["hand_l"])?,
            limb(&["upperarm_r"], &["lowerarm_r", "forearm_r"], &["hand_r"])?,
        ];
        let legs = [
            limb(&["thigh_l"], &["calf_l", "shin_l"], &["foot_l"])?,
            limb(&["thigh_r"], &["calf_r", "shin_r"], &["foot_r"])?,
        ];
        let head = at(&["head"])?;
        let floor = legs[0].tip.y.min(legs[1].tip.y);
        let scale = ((head.y - floor) / 1.50).clamp(0.5, 1.6);
        let spine = at(&["spine_01"])?;
        let hips = (legs[0].root + legs[1].root) * 0.5;
        let waist_y = hips.y.max(spine.y) + 0.03 * scale;
        Some(Self {
            scale,
            arms,
            legs,
            waist_y,
            spine: Vec3::new(0.0, waist_y, spine.z),
        })
    }

    /// Fold height at a point, from about -0.4 in a valley to 1 on a ridge.
    fn pattern(&self, point: Vec3, share: Share, style: FoldStyle) -> f32 {
        let s = self.scale;
        let spacing = style.spacing_m * s;
        let side = usize::from(point.x < 0.0);
        let mut height = 0.0;
        if share.arm > 0.01 {
            height += share.arm * self.sleeve(point, self.arms[side], spacing);
        }
        if share.leg > 0.01 {
            height += share.leg * self.trouser_leg(point, self.legs[side], spacing);
        }
        if share.trunk > 0.01 {
            height += share.trunk * self.trunk(point, self.arms[side], spacing, style.waist_gather);
        }
        // A slow swell so no part of the garment follows the body exactly.
        height + 0.14 * (noise(point / (0.13 * s)) - 0.5)
    }

    /// Rings that spiral round a sleeve, deepest inside the elbow and stacked at the cuff.
    fn sleeve(&self, point: Vec3, arm: Limb, spacing: f32) -> f32 {
        let s = self.scale;
        let (along, around) = arm.coordinates(point);
        let elbow = arm.upper_length();
        let wander = noise(Vec3::new(around.cos(), around.sin(), along / (0.09 * s)) * 1.7);
        // One turn of a helix per fold, so creases run diagonally as a twisted sleeve does.
        let helix = spacing * around / TAU + 0.5 * spacing * (2.0 * around).sin();
        let ridges = ridge((along + helix + 1.1 * spacing * wander) / spacing);
        let at_elbow = gauss((along - elbow) / (0.085 * s));
        let at_cuff = gauss((along - arm.length() * 0.93) / (0.07 * s));
        let at_shoulder = gauss(along / (0.09 * s));
        // The inside of the elbow faces forward in the bind pose.
        let inside = 0.6 + 0.4 * around.cos();
        let broken = 0.45 + 0.55 * smoothstep(0.25, 0.7, wander);
        ridges * broken * (0.14 + 0.90 * at_elbow * inside + 0.50 * at_cuff + 0.30 * at_shoulder)
    }

    /// Creases behind the knee, a stack above the ankle, and drag lines at the top of the thigh.
    fn trouser_leg(&self, point: Vec3, leg: Limb, spacing: f32) -> f32 {
        let s = self.scale;
        let (along, around) = leg.coordinates(point);
        let knee = leg.upper_length();
        let wander = noise(Vec3::new(around.cos(), around.sin(), along / (0.10 * s)) * 1.9 + 7.3);
        let helix = spacing * around / TAU + 0.5 * spacing * (2.0 * around).sin();
        let ridges = ridge((along + helix + 1.1 * spacing * wander) / spacing);
        let at_knee = gauss((along - knee) / (0.10 * s));
        let at_ankle = gauss((along - leg.length() * 0.9) / (0.11 * s));
        let at_hip = gauss(along / (0.10 * s));
        let broken = 0.4 + 0.6 * smoothstep(0.25, 0.7, wander);
        ridges * broken * (0.22 + 0.70 * at_knee + 0.85 * at_ankle + 0.40 * at_hip)
    }

    /// Gathers above and below the waist and drag lines fanning out of the armpit.
    fn trunk(&self, point: Vec3, arm: Limb, spacing: f32, waist_gather: f32) -> f32 {
        let s = self.scale;
        let around = (point.x - self.spine.x).atan2(point.z - self.spine.z);
        let above = point.y - self.waist_y;
        let wander = noise(Vec3::new(
            around.cos() * 2.3,
            point.y / (0.12 * s),
            around.sin() * 2.3,
        ));

        // Upright pipes where the waist is drawn in, a little longer above it than below.
        let girth = 0.94 * s;
        let pipes = (girth / spacing).round().max(6.0);
        let pipe_phase = around / TAU * pipes + 1.4 * wander + 0.8 * (above / (0.10 * s)).sin();
        let reach = if above > 0.0 { 0.14 * s } else { 0.08 * s };
        let gather = ridge(pipe_phase) * gauss(above / reach);

        // Drag lines radiating from the armpit across the chest and the shoulder blade.
        let pit = arm.root + Vec3::new(-arm.root.x.signum() * 0.035 * s, -0.075 * s, 0.0);
        let from_pit = point - pit;
        let fan_angle = from_pit.y.atan2(-from_pit.x.abs());
        let distance = Vec3::new(from_pit.x, from_pit.y, from_pit.z * 0.45).length();
        let fan = ridge(fan_angle / PI * 5.0 + 0.6 * wander)
            * smoothstep(0.03 * s, 0.08 * s, distance)
            * (1.0 - smoothstep(0.12 * s, 0.24 * s, distance));

        // Slack sagging in shallow sideways folds between the ribs and the waist.
        let sides = around.sin().abs();
        let sag = ridge(above / (spacing * 1.25) + 1.6 * wander)
            * gauss((above - 0.10 * s) / (0.09 * s))
            * (0.25 + 0.75 * sides);

        1.3 * waist_gather * gather + 0.55 * fan + 0.30 * sag
    }
}

/// A fold in cross-section: a rounded ridge between sharp valleys, from -0.4 to 0.6.
fn ridge(phase: f32) -> f32 {
    (phase * PI).sin().abs() - 0.4
}

fn gauss(x: f32) -> f32 {
    (-x * x).exp()
}

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth value noise in `0..1`.
fn noise(p: Vec3) -> f32 {
    let base = p.floor();
    let f = p - base;
    let f = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let corner = |dx: i32, dy: i32, dz: i32| {
        let cell = base.as_ivec3() + glam::IVec3::new(dx, dy, dz);
        let mut h = (cell.x as u32).wrapping_mul(0x8da6_b343)
            ^ (cell.y as u32).wrapping_mul(0xd816_3841)
            ^ (cell.z as u32).wrapping_mul(0xcb1a_b31f);
        h ^= h >> 13;
        h = h.wrapping_mul(0x5bd1_e995);
        h ^= h >> 15;
        (h & 0xffff) as f32 / 65_535.0
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), f.x);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), f.x);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), f.x);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), f.x);
    lerp(lerp(x00, x10, f.y), lerp(x01, x11, f.y), f.z)
}

#[cfg(test)]
mod tests {
    use ashlar_people::{FittedBone, MaterialBinding, PbrFallback};
    use glam::{Mat4, Quat, Vec2};

    use super::*;

    fn skeleton() -> FittedSkeleton {
        let bone = |name: &str, at: Vec3| FittedBone {
            name: name.into(),
            role: ashlar_people::infer_bone_role(name),
            parent: None,
            world_position: at,
            world_tail: at,
            world_rotation: Quat::IDENTITY,
            local_translation: at,
            local_rotation: Quat::IDENTITY,
            inverse_bind_matrix: Mat4::from_translation(-at),
            twist: None,
        };
        let mut bones = vec![
            bone("spine_01", Vec3::new(0.0, 1.0, 0.0)),
            bone("head", Vec3::new(0.0, 1.55, 0.0)),
        ];
        for (suffix, side) in [("l", 1.0), ("r", -1.0)] {
            for (name, at) in [
                ("upperarm", Vec3::new(0.18, 1.4, 0.0)),
                ("lowerarm", Vec3::new(0.38, 1.2, 0.0)),
                ("hand", Vec3::new(0.55, 1.0, 0.0)),
                ("thigh", Vec3::new(0.09, 0.95, 0.0)),
                ("calf", Vec3::new(0.09, 0.5, 0.0)),
                ("foot", Vec3::new(0.09, 0.08, 0.0)),
            ] {
                bones.push(bone(
                    &format!("{name}_{suffix}"),
                    at * Vec3::new(side, 1.0, 1.0),
                ));
            }
        }
        FittedSkeleton { bones }
    }

    /// An open tube round the trunk, `rings` high, bound to the spine.
    fn tube(radius: f32, y_lo: f32, y_hi: f32, rings: usize, name: &str) -> BakedMesh {
        let around = 48;
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for ring in 0..=rings {
            let y = y_lo + (y_hi - y_lo) * ring as f32 / rings as f32;
            for step in 0..around {
                let angle = step as f32 / around as f32 * TAU;
                positions.push(Vec3::new(angle.sin() * radius, y, angle.cos() * radius));
            }
        }
        for ring in 0..rings {
            for step in 0..around {
                let a = (ring * around + step) as u32;
                let b = (ring * around + (step + 1) % around) as u32;
                let (c, d) = (a + around as u32, b + around as u32);
                indices.extend([a, b, c, b, d, c]);
            }
        }
        let count = positions.len();
        BakedMesh {
            name: name.into(),
            normals: positions
                .iter()
                .map(|p| Vec3::new(p.x, 0.0, p.z).normalize())
                .collect(),
            positions,
            tangents: Vec::new(),
            uvs: vec![Vec2::ZERO; count],
            indices,
            joint_indices: vec![[0, 0, 0, 0]; count],
            joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; count],
            morph_targets: Vec::new(),
            material: MaterialBinding::new("cloth:linen", PbrFallback::default()),
            colors: Vec::new(),
        }
    }

    fn radius(p: Vec3) -> f32 {
        p.x.hypot(p.z)
    }

    #[test]
    fn twist_bones_dont_turn_a_sleeve_into_a_waist_measurement() {
        let mut rig = skeleton();
        let forearm = rig.find_bone("lowerarm_l").expect("left arm");
        let mut twist = rig.bones[forearm as usize].clone();
        twist.parent = Some(forearm);
        twist.role = Some(ashlar_people::BoneRole::Twist);
        twist.name = "roll_02".into();
        let index = rig.bones.len() as u16;
        rig.bones.push(twist);
        let spine = rig.find_bone("spine_01").expect("spine");
        let limbs = LimbWeights::new(&rig);
        let share = limbs.arm_share([index, forearm, spine, 0], [0.6, 0.1, 0.3, 0.]);
        assert!((share - 0.7).abs() < 0.001);
    }

    #[test]
    fn folds_move_the_cloth_but_leave_open_edges_alone() {
        let mut meshes = vec![tube(0.16, 0.9, 1.3, 24, "shirt")];
        let style = FoldStyle::for_material("cloth:linen").expect("linen folds");
        add_folds(&mut meshes, 0, &[], &skeleton(), style);
        let (lo, hi) = meshes[0]
            .positions
            .iter()
            .map(|p| radius(*p))
            .fold((f32::MAX, f32::MIN), |(lo, hi), r| (lo.min(r), hi.max(r)));
        assert!(hi - lo > 0.004, "folds should have depth, got {}", hi - lo);
        assert!(hi < 0.16 + 0.03, "folds should stay shallow, got {hi}");
        for p in meshes[0]
            .positions
            .iter()
            .filter(|p| p.y < 0.9001 || p.y > 1.2999)
        {
            assert!(
                (radius(*p) - 0.16).abs() < 4e-4,
                "open edges should not move, got {p}"
            );
        }
    }

    #[test]
    fn cloth_stays_flat_under_a_belt() {
        let style = FoldStyle::for_material("cloth:linen").expect("linen folds");
        let mut meshes = vec![
            tube(0.16, 0.9, 1.3, 24, "shirt"),
            tube(0.168, 1.07, 1.11, 4, "belt"),
        ];
        add_folds(&mut meshes, 0, &[1], &skeleton(), style);
        for p in meshes[0]
            .positions
            .iter()
            .filter(|p| (p.y - 1.09).abs() < 0.015)
        {
            assert!(radius(*p) < 0.1625, "cloth pokes through the belt at {p}");
        }
        assert_eq!(
            meshes[1].positions,
            tube(0.168, 1.07, 1.11, 4, "belt").positions
        );
    }

    #[test]
    fn stiff_materials_do_not_fold() {
        assert!(FoldStyle::for_material("leather:cured").is_none());
        assert!(FoldStyle::for_material("metal:forged_steel").is_none());
        assert!(FoldStyle::for_material("cloth:anything").is_some());
    }
}
