//! Rigid & articulated plate armour fitting (cuirass, pauldrons, vambraces,
//! greaves, helmets).
//!
//! Rigid steel plates must NOT rubber-deform with skin weights. Each plate
//! template is authored in normalized local cage space (`[-1, 1]^3`), fitted to
//! the deformed character's regional landmark bounding box with clearance, and
//! bound rigidly (`weight = 1.0`) to a single parent skeleton bone.

use ashlar_people::{
    BakedMesh, BodyRegionMask, CanonicalMesh, FittedSkeleton, HairClipMode, MaterialBinding,
    compute_mikktspace_tangents, compute_smooth_normals,
};
use glam::{Vec2, Vec3};

/// Rule selecting which canonical body regions define an armour piece's fit box.
#[derive(Clone, Copy, Debug)]
pub struct LandmarkBoxRule {
    /// Body regions whose deformed vertices bound this armour plate.
    pub fit_regions: BodyRegionMask,
    /// Radial clearance added to each half-extent in metres (to sit cleanly over under-layers).
    pub clearance_m: Vec3,
    /// Optional fixed local shift in metres relative to the fitted box center.
    pub center_offset_m: Vec3,
}

/// Rigid or articulated plate armour piece.
#[derive(Clone, Debug)]
pub struct RigidPlateArmor {
    /// Armour piece name (e.g. `"forged_cuirass"`).
    pub name: String,
    /// Canonical parent bone name this plate moves rigidly with (e.g. `"chest"`, `"upperarm_l"`).
    pub parent_bone_name: String,
    /// Anatomical bounding-box fit rule.
    pub fit_rule: LandmarkBoxRule,
    /// Body regions hidden underneath this armour plate.
    pub occludes: BodyRegionMask,
    /// Hair interaction mode (e.g. helmets hide or compress hair).
    pub hair_mode: HairClipMode,
    /// Vertices authored in normalized `[-1, 1]^3` cage space.
    pub normalized_positions: Vec<Vec3>,
    /// Primary UV coordinates.
    pub uvs: Vec<Vec2>,
    /// Triangle indices.
    pub indices: Vec<u32>,
    /// Material binding (e.g. `"steel:forged"`).
    pub material: MaterialBinding,
}

/// Fit a [`RigidPlateArmor`] onto a deformed character's anatomical bounding
/// box and bind every vertex rigidly (`weight = 1.0`) to its parent bone.
pub fn fit_rigid_plate(
    plate: &RigidPlateArmor,
    canonical: &CanonicalMesh,
    deformed_positions: &[Vec3],
    skeleton: &FittedSkeleton,
    extra_clearance_m: f32,
) -> BakedMesh {
    // Measure deformed bounding box over vertices belonging to `fit_regions`.
    let mut min_p = Vec3::splat(f32::INFINITY);
    let mut max_p = Vec3::splat(f32::NEG_INFINITY);
    let mut found = false;
    for (quad, &region) in canonical.quads.iter().zip(&canonical.face_regions) {
        if !plate.fit_rule.fit_regions.contains(region) {
            continue;
        }
        for &vi in quad {
            if let Some(&p) = deformed_positions.get(vi as usize) {
                min_p = min_p.min(p);
                max_p = max_p.max(p);
                found = true;
            }
        }
    }

    let (center, half_ext) = if found {
        let c = (min_p + max_p) * 0.5 + plate.fit_rule.center_offset_m;
        let h = (max_p - min_p) * 0.5 + plate.fit_rule.clearance_m + Vec3::splat(extra_clearance_m);
        (c, h.max(Vec3::splat(0.02)))
    } else {
        (Vec3::new(0.0, 1.25, 0.0), Vec3::splat(0.15))
    };

    let positions: Vec<Vec3> = plate
        .normalized_positions
        .iter()
        .map(|&np| center + np * half_ext)
        .collect();

    let bone_idx = resolve_bone_alias(skeleton, &plate.parent_bone_name);
    let v_count = positions.len();
    let joint_indices = vec![[bone_idx, 0, 0, 0]; v_count];
    let joint_weights = vec![[1.0, 0.0, 0.0, 0.0]; v_count];

    let normals = compute_smooth_normals(&positions, &plate.indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &plate.uvs, &plate.indices);

    BakedMesh {
        name: plate.name.clone(),
        positions,
        normals,
        tangents,
        uvs: plate.uvs.clone(),
        indices: plate.indices.clone(),
        joint_indices,
        joint_weights,
        morph_targets: Vec::new(),
        material: plate.material.clone(),
        colors: Vec::new(),
    }
}

fn resolve_bone_alias(skeleton: &FittedSkeleton, name: &str) -> u16 {
    if let Some(idx) = skeleton.find_standard(name) {
        return idx;
    }
    let aliases: &[&str] = match name {
        "chest" => &["spine_03", "spine_02", "chest"],
        "hips" => &["pelvis", "hips"],
        "forearm_l" => &["lowerarm_l", "forearm_l"],
        "forearm_r" => &["lowerarm_r", "forearm_r"],
        "shin_l" => &["calf_l", "shin_l"],
        "shin_r" => &["calf_r", "shin_r"],
        "neck" => &["neck_01", "neck"],
        _ => &[],
    };
    skeleton.find_any_standard(aliases).unwrap_or(0)
}
