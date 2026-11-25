//! Procedural starter equipment kit for Milestone 1 end-to-end verification.
//!
//! Exercises all three first-order equipment archetypes:
//! - Conforming garments (`starter_tunic`, `starter_trousers`) bound via
//!   tangent-frame barycentric cages + `BodyRegionMask` culling.
//! - Rigid plate armour (`starter_cuirass`, `starter_pauldron_l/r`) fitted via
//!   anatomical landmark boxes + single-bone rigid weights.
//! - Rigid socket attachments (`starter_longsword`, `starter_kite_shield`).

use std::f32::consts::{FRAC_PI_2, TAU};

use ashlar_people::{
    BodyPack, BodyRegion, BodyRegionMask, CanonicalMesh, HairClipMode, MaterialBinding,
    MaterialParam, PbrFallback, SocketId, compute_smooth_normals,
};
use glam::{Quat, Vec2, Vec3};

use crate::{
    armor::{LandmarkBoxRule, RigidPlateArmor},
    attachment::SocketAttachment,
    garment::{ConformingGarment, GarmentLayer, bind_garment_to_canonical},
};

/// Build a conforming linen tunic with clean tailored collar, sleeve cuffs,
/// and waist hem, bound via tangent-frame barycentrics.
pub fn starter_tunic(pack: &BodyPack) -> ConformingGarment {
    let (pos, uvs, idx) = extract_tailored_shell(&pack.mesh, 0.515, 0.820, 0.30, 0.008, true);
    let mat = MaterialBinding::new(
        "cloth:linen_tunic",
        PbrFallback {
            base_color: [0.11, 0.18, 0.28, 1.0],
            metallic: 0.0,
            roughness: 0.86,
            ior: 1.5,
            clearcoat: 0.0,
            clearcoat_roughness: 0.5,
        },
    )
    .with_param("dye", MaterialParam::Color([0.11, 0.18, 0.28]));

    // Only occlude regions strictly inside the tunic coverage (never Chest/collarbone,
    // which stays visible around the crew neckline!).
    let safe_occlude = BodyRegion::Abdomen.bit().with(BodyRegion::LowerBack);

    bind_garment_to_canonical(
        "linen_tunic",
        GarmentLayer::Mid,
        safe_occlude,
        HairClipMode::Full,
        &pos,
        uvs,
        idx,
        mat,
        &pack.mesh,
    )
}

/// Build conforming wool trousers with clean waistband and ankle cuffs.
pub fn starter_trousers(pack: &BodyPack) -> ConformingGarment {
    let regions = BodyRegionMask::UPPER_LEGS.union(BodyRegionMask::LOWER_LEGS);
    let (pos, uvs, idx) = extract_tailored_shell(&pack.mesh, 0.065, 0.545, 0.28, 0.007, false);
    let mat = MaterialBinding::new(
        "cloth:wool_trousers",
        PbrFallback {
            base_color: [0.12, 0.10, 0.08, 1.0],
            metallic: 0.0,
            roughness: 0.88,
            ior: 1.5,
            clearcoat: 0.0,
            clearcoat_roughness: 0.5,
        },
    )
    .with_param("wear", MaterialParam::Float(0.25));

    bind_garment_to_canonical(
        "wool_trousers",
        GarmentLayer::Mid,
        regions,
        HairClipMode::Full,
        &pos,
        uvs,
        idx,
        mat,
        &pack.mesh,
    )
}

/// Build a rigid forged-steel chest cuirass fitted to the torso landmark box.
pub fn starter_cuirass() -> RigidPlateArmor {
    // Contoured breastplate shell in normalized [-1, 1]^3 cage space.
    let rings: &[(f32, f32, f32)] = &[
        (-0.92, 0.86, 0.88),
        (-0.45, 0.92, 0.96),
        (0.15, 1.02, 1.08),
        (0.65, 1.04, 1.04),
        (0.96, 0.80, 0.84),
    ];
    let (positions, uvs, indices) = build_contoured_tube(rings, 20);
    let mat = MaterialBinding::new(
        "metal:forged_steel",
        PbrFallback {
            base_color: [0.62, 0.65, 0.70, 1.0],
            metallic: 0.92,
            roughness: 0.28,
            ior: 1.5,
            clearcoat: 0.15,
            clearcoat_roughness: 0.2,
        },
    )
    .with_param("wear", MaterialParam::Float(0.35));

    RigidPlateArmor {
        name: "forged_cuirass".into(),
        parent_bone_name: "chest".into(),
        fit_rule: LandmarkBoxRule {
            fit_regions: BodyRegionMask::TORSO,
            clearance_m: Vec3::new(0.020, 0.005, 0.022),
            center_offset_m: Vec3::new(0.0, 0.02, 0.005),
        },
        occludes: BodyRegionMask::TORSO,
        hair_mode: HairClipMode::Full,
        normalized_positions: positions,
        uvs,
        indices,
        material: mat,
    }
}

/// Build a rigid forged-steel shoulder pauldron for the left (`left = true`)
/// or right (`left = false`) arm.
pub fn starter_pauldron(left: bool) -> RigidPlateArmor {
    let (name, bone, reg, sign) = if left {
        (
            "steel_pauldron_l",
            "upperarm_l",
            BodyRegion::ShoulderL,
            1.0_f32,
        )
    } else {
        (
            "steel_pauldron_r",
            "upperarm_r",
            BodyRegion::ShoulderR,
            -1.0_f32,
        )
    };
    let (positions, uvs, indices) = build_dome_shell(14, 7);
    let mat = MaterialBinding::new(
        "metal:forged_steel",
        PbrFallback {
            base_color: [0.58, 0.61, 0.66, 1.0],
            metallic: 0.92,
            roughness: 0.30,
            ior: 1.5,
            clearcoat: 0.12,
            clearcoat_roughness: 0.22,
        },
    );
    RigidPlateArmor {
        name: name.into(),
        parent_bone_name: bone.into(),
        fit_rule: LandmarkBoxRule {
            fit_regions: reg.bit(),
            clearance_m: Vec3::new(0.028, 0.026, 0.028),
            center_offset_m: Vec3::new(sign * 0.015, 0.02, 0.0),
        },
        occludes: BodyRegionMask::NONE,
        hair_mode: HairClipMode::Full,
        normalized_positions: positions,
        uvs,
        indices,
        material: mat,
    }
}

/// Build a procedural steel longsword mounted to [`SocketId::HandGripR`].
pub fn starter_longsword() -> SocketAttachment {
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();

    // Grip along +Z (origin at palm center), blade extending forward along +Z.
    // Pommel
    push_box(
        &mut positions,
        &mut uvs,
        &mut indices,
        Vec3::new(0.0, 0.0, -0.15),
        Vec3::new(0.022, 0.022, 0.022),
    );
    // Handle
    push_box(
        &mut positions,
        &mut uvs,
        &mut indices,
        Vec3::new(0.0, 0.0, -0.04),
        Vec3::new(0.015, 0.018, 0.10),
    );
    // Crossguard
    push_box(
        &mut positions,
        &mut uvs,
        &mut indices,
        Vec3::new(0.0, 0.0, 0.07),
        Vec3::new(0.014, 0.115, 0.014),
    );
    // Tapered double-edged blade (0.08..0.88m)
    let blade_base = positions.len() as u32;
    let sections: &[(f32, f32, f32)] = &[
        (0.08, 0.008, 0.026),
        (0.45, 0.006, 0.022),
        (0.76, 0.004, 0.015),
        (0.90, 0.001, 0.001),
    ];
    for (s_idx, &(z, hx, hy)) in sections.iter().enumerate() {
        let v = (s_idx as f32) / ((sections.len() - 1) as f32);
        positions.push(Vec3::new(0.0, hy, z));
        positions.push(Vec3::new(hx, 0.0, z));
        positions.push(Vec3::new(0.0, -hy, z));
        positions.push(Vec3::new(-hx, 0.0, z));
        uvs.push(Vec2::new(0.0, v));
        uvs.push(Vec2::new(0.25, v));
        uvs.push(Vec2::new(0.5, v));
        uvs.push(Vec2::new(0.75, v));
    }
    for s in 0..(sections.len() - 1) {
        let r0 = blade_base + (s as u32) * 4;
        let r1 = r0 + 4;
        for k in 0..4u32 {
            let kn = (k + 1) % 4;
            indices.extend_from_slice(&[r0 + k, r0 + kn, r1 + kn, r0 + k, r1 + kn, r1 + k]);
        }
    }

    SocketAttachment {
        name: "steel_longsword".into(),
        socket: SocketId::HandGripR,
        local_offset: Vec3::ZERO,
        local_rotation: Quat::IDENTITY,
        hair_mode: HairClipMode::Full,
        positions,
        uvs,
        indices,
        material: MaterialBinding::new(
            "metal:blade_steel",
            PbrFallback {
                base_color: [0.76, 0.78, 0.82, 1.0],
                metallic: 0.95,
                roughness: 0.22,
                ior: 1.5,
                clearcoat: 0.1,
                clearcoat_roughness: 0.15,
            },
        ),
    }
}

/// Build a procedural kite shield mounted to [`SocketId::ForearmShieldL`].
pub fn starter_kite_shield() -> SocketAttachment {
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();

    // Shield faces outward along +Z in socket space (which maps to outward +X on left forearm).
    let profile: &[(f32, f32)] = &[
        (0.0, 0.26),
        (0.20, 0.24),
        (0.23, 0.08),
        (0.17, -0.14),
        (0.0, -0.34),
        (-0.17, -0.14),
        (-0.23, 0.08),
        (-0.20, 0.24),
    ];
    let n = profile.len() as u32;
    let thickness = 0.018;

    // Front center + ring, back center + ring
    let front_c = positions.len() as u32;
    positions.push(Vec3::new(0.0, 0.0, thickness));
    uvs.push(Vec2::new(0.5, 0.5));
    let front_ring = positions.len() as u32;
    for &(x, y) in profile {
        positions.push(Vec3::new(x, y, thickness * 0.65));
        uvs.push(Vec2::new(0.5 + x * 1.8, 0.5 + y * 1.4));
    }
    let back_c = positions.len() as u32;
    positions.push(Vec3::new(0.0, 0.0, 0.0));
    uvs.push(Vec2::new(0.5, 0.5));
    let back_ring = positions.len() as u32;
    for &(x, y) in profile {
        positions.push(Vec3::new(x, y, 0.0));
        uvs.push(Vec2::new(0.5 + x * 1.8, 0.5 + y * 1.4));
    }

    for i in 0..n {
        let next = (i + 1) % n;
        // Front face (+Z)
        indices.extend_from_slice(&[front_c, front_ring + next, front_ring + i]);
        // Back face (-Z)
        indices.extend_from_slice(&[back_c, back_ring + i, back_ring + next]);
        // Rim
        indices.extend_from_slice(&[
            front_ring + i,
            front_ring + next,
            back_ring + next,
            front_ring + i,
            back_ring + next,
            back_ring + i,
        ]);
    }

    SocketAttachment {
        name: "oak_kite_shield".into(),
        socket: SocketId::ForearmShieldL,
        local_offset: Vec3::new(0.0, 0.0, 0.015),
        local_rotation: Quat::from_rotation_y(0.0),
        hair_mode: HairClipMode::Full,
        positions,
        uvs,
        indices,
        material: MaterialBinding::new(
            "wood:oak_painted_shield",
            PbrFallback {
                base_color: [0.36, 0.21, 0.12, 1.0],
                metallic: 0.15,
                roughness: 0.62,
                ior: 1.5,
                clearcoat: 0.05,
                clearcoat_roughness: 0.4,
            },
        ),
    }
}

/// Extract faces within clean normalized height `[y_min_frac, y_max_frac]` and
/// lateral span `|x| <= max_x_frac * height` so starter garments have crisp,
/// tailored horizontal hems and sleeve cuffs rather than jagged bone borders.
#[allow(clippy::too_many_lines)]
fn extract_tailored_shell(
    canonical: &CanonicalMesh,
    y_min_frac: f32,
    y_max_frac: f32,
    max_x_frac: f32,
    inflate_m: f32,
    exclude_legs: bool,
) -> (Vec<Vec3>, Vec<Vec2>, Vec<u32>) {
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for q in &canonical.quads {
        for &vi in q {
            let y = canonical.positions[vi as usize].y;
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    let height = (max_y - min_y).max(0.1);
    let max_x = max_x_frac * height;

    let mut remap = vec![None::<u32>; canonical.positions.len()];
    let mut pos = Vec::new();
    let mut uvs = Vec::new();
    let mut idx = Vec::new();

    let mut get_v = |old: u32| -> u32 {
        if let Some(n) = remap[old as usize] {
            return n;
        }
        let n = pos.len() as u32;
        remap[old as usize] = Some(n);
        pos.push(canonical.positions[old as usize]);
        uvs.push(canonical.uvs[old as usize]);
        n
    };

    for (q, &r) in canonical.quads.iter().zip(&canonical.face_regions) {
        if matches!(
            r,
            BodyRegion::Face
                | BodyRegion::Scalp
                | BodyRegion::Ears
                | BodyRegion::Neck
                | BodyRegion::HandL
                | BodyRegion::HandR
                | BodyRegion::Feet
        ) {
            continue;
        }
        if exclude_legs
            && matches!(
                r,
                BodyRegion::ThighL | BodyRegion::ThighR | BodyRegion::ShinL | BodyRegion::ShinR
            )
        {
            continue;
        }
        if !exclude_legs
            && matches!(
                r,
                BodyRegion::ForearmL
                    | BodyRegion::ForearmR
                    | BodyRegion::UpperArmL
                    | BodyRegion::UpperArmR
            )
        {
            continue;
        }
        let c = (canonical.positions[q[0] as usize]
            + canonical.positions[q[1] as usize]
            + canonical.positions[q[2] as usize]
            + canonical.positions[q[3] as usize])
            * 0.25;
        let yf = (c.y - min_y) / height;
        if yf < y_min_frac || yf > y_max_frac || c.x.abs() > max_x {
            continue;
        }

        let a = get_v(q[0]);
        let b = get_v(q[1]);
        let cc = get_v(q[2]);
        idx.extend_from_slice(&[a, b, cc]);
        if q[2] != q[3] {
            let d = get_v(q[3]);
            idx.extend_from_slice(&[a, cc, d]);
        }
    }

    // Clamp extreme hem/collar vertices cleanly onto the target cut planes, then
    // smooth open boundary loops so necklines, hems, and sleeve cuffs read tailored.
    let y_lo = min_y + y_min_frac * height;
    let y_hi = min_y + y_max_frac * height;
    for p in &mut pos {
        p.y = p.y.clamp(y_lo, y_hi);
        p.x = p.x.clamp(-max_x, max_x);
    }

    let mut edge_counts: std::collections::HashMap<(u32, u32), u32> =
        std::collections::HashMap::new();
    for tri in idx.as_chunks::<3>().0 {
        for k in 0..3 {
            let a = tri[k];
            let b = tri[(k + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut border_nbrs: Vec<Vec<u32>> = vec![Vec::new(); pos.len()];
    for (&(a, b), &cnt) in &edge_counts {
        if cnt == 1 {
            border_nbrs[a as usize].push(b);
            border_nbrs[b as usize].push(a);
        }
    }
    let mut scratch = pos.clone();
    for _ in 0..3 {
        for (i, nbrs) in border_nbrs.iter().enumerate() {
            if nbrs.len() == 2 {
                let avg = (pos[nbrs[0] as usize] + pos[nbrs[1] as usize]) * 0.5;
                scratch[i] = pos[i].lerp(avg, 0.42);
            } else {
                scratch[i] = pos[i];
            }
        }
        pos.copy_from_slice(&scratch);
    }

    let normals = compute_smooth_normals(&pos, &idx);
    for (p, n) in pos.iter_mut().zip(&normals) {
        *p += *n * inflate_m;
    }
    (pos, uvs, idx)
}

fn build_contoured_tube(
    rings: &[(f32, f32, f32)],
    segs: usize,
) -> (Vec<Vec3>, Vec<Vec2>, Vec<u32>) {
    let mut pos = Vec::new();
    let mut uvs = Vec::new();
    let mut idx = Vec::new();
    for (ri, &(y, rx, rz)) in rings.iter().enumerate() {
        let v = (ri as f32) / ((rings.len() - 1) as f32);
        for s in 0..segs {
            let u = (s as f32) / (segs as f32);
            let (sn, cs) = (u * TAU).sin_cos();
            pos.push(Vec3::new(sn * rx, y, cs * rz));
            uvs.push(Vec2::new(u, v));
        }
    }
    let n = segs as u32;
    for r in 0..(rings.len() - 1) {
        let r0 = (r as u32) * n;
        let r1 = r0 + n;
        for s in 0..n {
            let sn = (s + 1) % n;
            idx.extend_from_slice(&[r0 + s, r0 + sn, r1 + sn, r0 + s, r1 + sn, r1 + s]);
        }
    }
    (pos, uvs, idx)
}

fn build_dome_shell(segs: usize, rings: usize) -> (Vec<Vec3>, Vec<Vec2>, Vec<u32>) {
    let mut pos = Vec::new();
    let mut uvs = Vec::new();
    let mut idx = Vec::new();
    for r in 0..=rings {
        let v = (r as f32) / (rings as f32);
        let phi = v * FRAC_PI_2;
        let y = phi.sin() * 1.1 - 0.15;
        let rad = phi.cos().max(0.05);
        for s in 0..segs {
            let u = (s as f32) / (segs as f32);
            let (sn, cs) = (u * TAU).sin_cos();
            pos.push(Vec3::new(sn * rad, y, cs * rad));
            uvs.push(Vec2::new(u, v));
        }
    }
    let n = segs as u32;
    for r in 0..rings {
        let r0 = (r as u32) * n;
        let r1 = r0 + n;
        for s in 0..n {
            let sn = (s + 1) % n;
            idx.extend_from_slice(&[r0 + s, r0 + sn, r1 + sn, r0 + s, r1 + sn, r1 + s]);
        }
    }
    (pos, uvs, idx)
}

fn push_box(
    positions: &mut Vec<Vec3>,
    uvs: &mut Vec<Vec2>,
    indices: &mut Vec<u32>,
    center: Vec3,
    half: Vec3,
) {
    let base = positions.len() as u32;
    let corners = [
        Vec3::new(-half.x, -half.y, -half.z),
        Vec3::new(half.x, -half.y, -half.z),
        Vec3::new(half.x, half.y, -half.z),
        Vec3::new(-half.x, half.y, -half.z),
        Vec3::new(-half.x, -half.y, half.z),
        Vec3::new(half.x, -half.y, half.z),
        Vec3::new(half.x, half.y, half.z),
        Vec3::new(-half.x, half.y, half.z),
    ];
    for c in corners {
        positions.push(center + c);
        uvs.push(Vec2::new(0.5, 0.5));
    }
    let faces: &[[u32; 4]] = &[
        [4, 5, 6, 7], // +Z
        [1, 0, 3, 2], // -Z
        [5, 1, 2, 6], // +X
        [0, 4, 7, 3], // -X
        [7, 6, 2, 3], // +Y
        [0, 1, 5, 4], // -Y
    ];
    for f in faces {
        indices.extend_from_slice(&[
            base + f[0],
            base + f[1],
            base + f[2],
            base + f[0],
            base + f[2],
            base + f[3],
        ]);
    }
}
