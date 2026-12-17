//! Leather gloves and articulated dorsal plates fitted to the hand skeleton.

use ashlar_people::{BakedMesh, BodyRegion, MaterialBinding};
use glam::Vec2;

use crate::{BodyProfile, PanelMesh, PanelVertex, surface::RaySurface};

/// Fit gloves to both hands. On rigs with index and little finger joints, a
/// wrist lame, metacarpal plate and knuckle lame follow each hand.
pub fn build_gauntlets(
    profile: &BodyProfile<'_>,
    leather: MaterialBinding,
    metal: MaterialBinding,
) -> Vec<BakedMesh> {
    fit_gloves(profile, leather, Some(metal))
}

pub(crate) struct TrainingGloves;

impl crate::wardrobe::EquipmentPartBuilder for TrainingGloves {
    fn build(&self, ctx: &crate::wardrobe::EquipmentBuildContext<'_>) -> crate::TailoredOutput {
        let w = ctx.wardrobe;
        let leather = crate::tailor::make_material_binding(
            "leather:cured",
            w.trim_color,
            None,
            0.,
            0.62,
            w.wear,
        );
        crate::TailoredOutput {
            meshes: fit_gloves(ctx.profile, leather, None),
            cloth: vec![],
        }
    }

    fn layer_thickness_m(&self) -> f32 {
        0.
    }
}

/// Work gloves of a soft polymer, in the wardrobe's leather tint.
pub(crate) struct WorkGloves;

impl crate::wardrobe::EquipmentPartBuilder for WorkGloves {
    fn build(&self, ctx: &crate::wardrobe::EquipmentBuildContext<'_>) -> crate::TailoredOutput {
        let w = ctx.wardrobe;
        let polymer = crate::tailor::make_material_binding(
            "polymer:gloves",
            w.leather_tint,
            None,
            0.,
            0.62,
            w.wear,
        );
        crate::TailoredOutput {
            meshes: fit_gloves(ctx.profile, polymer, None),
            cloth: vec![],
        }
    }

    fn layer_thickness_m(&self) -> f32 {
        0.
    }
}

fn fit_gloves(
    profile: &BodyProfile<'_>,
    leather: MaterialBinding,
    metal: Option<MaterialBinding>,
) -> Vec<BakedMesh> {
    let scale = profile.height / 1.75;
    let mut gloves = PanelMesh::default();
    let mut used = vec![None; profile.deformed.len()];
    let mut plates = PanelMesh::default();
    for (side, hand, index, pinky, mask) in [
        (
            1.,
            "hand_l",
            "index_01_l",
            "pinky_01_l",
            BodyRegion::HandL.bit().with(BodyRegion::WristL),
        ),
        (
            -1.,
            "hand_r",
            "index_01_r",
            "pinky_01_r",
            BodyRegion::HandR.bit().with(BodyRegion::WristR),
        ),
    ] {
        let wrist = profile.bone_pos(&[hand], glam::Vec3::new(side * 0.30, 0.61, 0.09));
        let knuckles = profile
            .bone_pos(&[index], glam::Vec3::new(side * 0.33, 0.58, 0.09))
            .midpoint(profile.bone_pos(&[pinky], glam::Vec3::new(side * 0.33, 0.58, 0.09)));
        let palm = knuckles - wrist;
        for (face, region) in profile
            .canonical
            .quads
            .iter()
            .zip(&profile.canonical.face_regions)
        {
            if !mask.contains(*region) {
                continue;
            }
            if metal.is_none() {
                let center = face
                    .iter()
                    .map(|&id| profile.deformed[id as usize])
                    .sum::<glam::Vec3>()
                    * 0.25;
                if (center - wrist).dot(palm) > 1.18 * palm.length_squared() {
                    continue;
                }
            }
            let ids = face.map(|id| {
                let i = id as usize;
                *used[i].get_or_insert_with(|| {
                    gloves.vertex(
                        PanelVertex {
                            p: profile.deformed[i] + profile.def_normals[i] * (0.0024 * scale),
                            joints: profile.canonical.joint_indices[i],
                            weights: ashlar_people::normalize_weights(
                                profile.canonical.joint_weights[i],
                            ),
                        },
                        profile.canonical.uvs[i],
                    )
                })
            });
            gloves.triangle([ids[0], ids[1], ids[2]]);
            if ids[2] != ids[3] {
                gloves.triangle([ids[0], ids[2], ids[3]]);
            }
        }
        if metal.is_some() {
            add_plates(profile, &mut plates, [hand, index, pinky], mask, side);
        }
    }
    let mut meshes = Vec::new();
    if !gloves.points.is_empty() {
        let name = if metal.is_some() {
            "gauntlet_gloves"
        } else {
            "training_gloves"
        };
        meshes.push(gloves.finish(name.into(), leather));
    }
    if let Some(metal) = metal
        && !plates.points.is_empty()
    {
        meshes.push(plates.finish("gauntlet_plates".into(), metal));
    }
    meshes
}

fn add_plates(
    profile: &BodyProfile<'_>,
    plates: &mut PanelMesh,
    joints: [&str; 3],
    mask: ashlar_people::BodyRegionMask,
    side: f32,
) {
    let scale = profile.height / 1.75;
    let [Some(wrist), Some(first), Some(last)] =
        joints.map(|n| profile.skeleton.find_any_standard(&[n]))
    else {
        return;
    };
    let [root, a, b] =
        [wrist, first, last].map(|id| profile.skeleton.bones[id as usize].world_position);
    let knuckles = (a + b) * 0.5;
    let across = a - b;
    let mut dorsal = (knuckles - root).cross(across).normalize_or_zero();
    if dorsal.x * side < 0. {
        dorsal = -dorsal;
    }
    let surface = RaySurface::new(profile, mask);
    for (start, end, lift) in [(0.0, 0.29, 0.003), (0.20, 0.86, 0.005), (0.78, 1.10, 0.003)] {
        plates.patch(
            16,
            8,
            dorsal.dot(across.cross(knuckles - root)) < 0.,
            |u, v| {
                let cross = 2. * u - 1.;
                let t = start + (end - start) * v - 0.075 * cross * cross;
                let width = 0.42 + 0.23 * t;
                let center = root.lerp(knuckles, t) + across * cross * width;
                let probe = center + dorsal * (0.075 * scale);
                let skin = surface
                    .radius(probe, -dorsal, 0.11 * scale)
                    .map_or(center + dorsal * (0.012 * scale), |depth| {
                        probe - dorsal * depth
                    });
                let rim = 0.0018 * (1. - v).powi(4);
                let raised = (0.004 + lift * (1. - cross * cross) + rim) * scale;
                (
                    PanelVertex::rigid(skin + dorsal * raised, wrist),
                    Vec2::new(u, 0.12 + v * 0.76),
                )
            },
        );
    }
}
