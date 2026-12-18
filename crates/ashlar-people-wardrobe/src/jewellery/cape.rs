//! Sew the top of a shoulder half-cape into the pleats beneath a pin.
use super::Brooch;
use crate::{
    BodyProfile, PanelMesh, PanelVertex, TailoredOutput, WardrobeError, pattern::FittingSkin,
    surface::RaySurface,
};
use ashlar_people::BakedMesh;
use glam::{FloatExt, Vec2, Vec3, vec3};
use std::f32::consts::{FRAC_PI_2, TAU};

const ROWS: usize = 28;
fn ease(t: f32) -> f32 {
    let u = t.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

// A nearest-triangle transfer has a hard edge at the waist where
// the fitted coat stops. Use continuous weights down the spine.
fn hang(
    back: &mut BakedMesh,
    profile: &BodyProfile<'_>,
    axis: f32,
    rays: &RaySurface,
    skin: &FittingSkin<'_>,
) {
    let scale = profile.height / 1.75;
    let pelvis = profile.bone(&["pelvis", "hips"]);
    let waist = profile.waist_y();
    let collar = profile.collar_y();
    for (i, point) in back.positions.iter_mut().enumerate() {
        let depth = ((collar - point.y) / scale).clamp(0., 1.);
        let from = point.with_z(axis - 0.42 * scale);
        if let Some(reach) = rays.radius(from, Vec3::Z, 0.42 * scale) {
            point.z = point.z.min(from.z + reach - 0.012 * scale);
        }
        // At the outside edge the sleeve sweeps back on a long stride.
        // Let the cut bell out over that arm, then over the seat.
        let outside = ease((point.x / scale - 0.105) / 0.085);
        let swing = ease(depth / 0.21) * (1. - ease((depth - 0.30) / 0.22));
        point.z -= scale
            * (0.018
                + 0.023 * depth
                + 0.017 * outside * swing
                + 0.014 * ease((depth - 0.33) / 0.14));
        // Project onto the central span of the back where the same
        // panel continues, even at the shoulder or beyond the coat hem.
        let anchor = vec3(
            point.x.clamp(-0.088 * scale, 0.088 * scale),
            point.y.clamp(waist + 0.012 * scale, collar - 0.062 * scale),
            axis - 0.4 * scale,
        );
        let support = anchor
            + Vec3::Z
                * rays
                    .radius(anchor, Vec3::Z, 0.4 * scale)
                    .unwrap_or(0.299 * scale);
        let mut pt = PanelVertex::rigid(support, pelvis);
        skin.fit(&mut pt, 0., 1.);
        let hip = ease((waist - point.y + 0.113 * scale) / (0.206 * scale));
        let (joints, weights) = crate::garment::transfer_triangle_weights(
            [0, 1, 1],
            [1. - hip, hip, 0.],
            &[pt.joints, [pelvis, 0, 0, 0]],
            &[pt.weights, [1., 0., 0., 0.]],
        );
        back.joint_indices[i] = joints;
        back.joint_weights[i] = weights;
    }
    back.normals = ashlar_people::compute_smooth_normals(&back.positions, &back.indices);
    back.tangents = ashlar_people::compute_mikktspace_tangents(
        &back.positions,
        &back.normals,
        &back.uvs,
        &back.indices,
    );
}

impl Brooch {
    pub(crate) fn fasten(
        self,
        profile: &BodyProfile<'_>,
        upper: &BakedMesh,
        out: &mut TailoredOutput,
    ) -> Result<(), WardrobeError> {
        let (pin, normal) = self.seat(profile, std::slice::from_ref(upper))?;
        let back = out
            .meshes
            .iter_mut()
            .find(|piece| piece.name == "half_cape")
            .ok_or(WardrobeError::Jewellery("no half-cape panel"))?;
        let across = back.uvs.iter().take_while(|uv| uv.y == 0.).count();
        if across < 3 {
            return Err(WardrobeError::Jewellery("missing cape yoke"));
        }
        let scale = profile.height / 1.75;
        let axis = profile.bone_pos(&["neck_01", "neck"], vec3(0., 0.83, 0.)).z;
        let centre = vec3(0., profile.collar_y() - 0.091 * scale, axis);
        let angle = |point: Vec3| (point.y - centre.y).atan2(point.z - centre.z);
        let rays = RaySurface::from_mesh(upper);
        let skin = FittingSkin::garment(upper);
        hang(back, profile, axis, &rays, &skin);
        if let Some(sim) = out.cloth.iter_mut().find(|sim| sim.mesh_name == back.name) {
            *sim = crate::ClothSimData::from_mesh(
                back,
                std::mem::take(&mut sim.pin_weights),
                sim.params,
            );
        }
        let mut front = PanelMesh::default();
        let mut grid = Vec::new();

        for row in 0..=ROWS {
            let along = row as f32 / ROWS as f32;
            let crest = (along * std::f32::consts::PI).sin();
            let mut ring = Vec::with_capacity(across);
            for col in 0..across {
                let u = col as f32 / (across - 1) as f32;
                let end = back.positions[col];
                let fold = (TAU * 3. * u + along * 0.7).sin() * crest;
                // A dart over the shoulder keeps the inner edge clear of the neck.
                let seam = scale * (0.172 - 0.074 * u);
                let from = pin.p
                    + normal * 0.002
                    + normal.cross(Vec3::Y).normalize_or(Vec3::NEG_X) * ((u - 0.5) * 0.009 * scale);
                let (x, radians) = if row * 2 <= ROWS {
                    let t = 2. * along;
                    (from.x.lerp(seam, t), angle(pin.p).lerp(FRAC_PI_2, t))
                } else {
                    let t = 2. * along - 1.;
                    let sweep = angle(end).rem_euclid(TAU);
                    (
                        seam.lerp(end.x, ease((t - 0.4) / 0.60)),
                        FRAC_PI_2.lerp(sweep, t),
                    )
                };
                let origin = centre.with_x(x);
                let dir = vec3(0., radians.sin(), radians.cos());
                let distance = rays
                    .reach(origin, dir, 0.35 * scale)
                    .unwrap_or(0.11 * scale);
                let on_top = origin + dir * (distance + (0.011 + 0.003 * fold) * scale);
                let mut pt = pin;
                pt.p = if row * 2 <= ROWS {
                    from.lerp(on_top, (along * 6.).min(1.))
                } else {
                    end.lerp(on_top, ((1. - along) * 6.).min(1.))
                };
                skin.fit(&mut pt, 0.004 * scale, 1.);
                if along > 0.5 {
                    let mix = ease((along - 0.72) / 0.27);
                    (pt.joints, pt.weights) = crate::garment::transfer_triangle_weights(
                        [0, 1, 1],
                        [1. - mix, mix, 0.],
                        &[pt.joints, back.joint_indices[col]],
                        &[pt.weights, back.joint_weights[col]],
                    );
                }
                if row == 0 {
                    pt = PanelVertex { p: from, ..pin };
                } else if row == ROWS {
                    // Copy the entire seam, weights included. Neither a
                    // lifted arm nor a head turn may tear it open.
                    pt = PanelVertex {
                        p: end,
                        joints: back.joint_indices[col],
                        weights: back.joint_weights[col],
                    };
                }
                ring.push(front.vertex(pt, Vec2::new(u, along * 0.7)));
            }
            if !grid.is_empty() {
                for col in 1..across {
                    front.quad([grid[col - 1], grid[col], ring[col], ring[col - 1]], true);
                }
            }
            grid = ring;
        }
        let yoke = front.finish("half_cape_yoke".into(), back.material.clone());
        out.meshes
            .retain(|mesh| !matches!(mesh.name.as_str(), "half_cape_facings" | "half_cape_clasp"));
        out.meshes.push(yoke);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Alloy, CloakStyle, EquipmentLoadout, Jewellery, Motif, OutfitPreset, assemble_wardrobe,
    };
    use ashlar_people::{CharacterSpec, build_synthetic_pack};
    #[test]
    fn a_brooch_replaces_the_clasp_and_the_yoke_is_sewn_to_the_cape() {
        let mut cut = OutfitPreset::Traveler.build();
        let pack = build_synthetic_pack();
        let dress = |cut: &crate::WardrobeSpec| {
            assemble_wardrobe(
                &pack,
                &CharacterSpec::default(),
                cut,
                &EquipmentLoadout::default(),
            )
        };
        cut.cloak = CloakStyle::None;
        cut.jewellery = Some(Jewellery {
            brooch: Some(Brooch {
                motif: Motif::Wheat,
                metal: Alloy::Silver,
                at_mm: [86., 73.],
                height_mm: 75.,
                turn_deg: 20.,
                pins_cape: true,
            }),
            necklace: None,
        });
        assert!(dress(&cut).is_err(), "a missing cape is an authoring error");
        cut.cloak = CloakStyle::ShoulderHalfCape;
        let dressed = dress(&cut).expect("pinned to the shoulder");
        let find = |name: &str| {
            dressed
                .skinned_equipment
                .iter()
                .find(|mesh| mesh.name == name)
        };
        assert!(find("half_cape_clasp").is_none());
        assert!(find("jewellery_brooch").is_some());
        let back = find("half_cape").expect("cape");
        let front = find("half_cape_yoke").expect("yoke");
        let width = back.uvs.iter().take_while(|uv| uv.y == 0.).count();
        let end = front.positions.len() - width;
        assert_eq!(front.positions[end..], back.positions[..width]);
        assert_eq!(front.joint_indices[end..], back.joint_indices[..width]);
        assert_eq!(front.joint_weights[end..], back.joint_weights[..width]);
        assert!(front.positions.iter().all(|p| p.is_finite()));
    }
}
