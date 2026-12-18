//! A chain laid against the neck, with a pendant at the centre front.
//! Measure its actual length before spacing the links. Sampling links at
//! equal angles would prise them apart where they climb the collarbones.
use super::{Alloy, Bench};
use crate::{
    BodyProfile, PanelMesh, PanelVertex, WardrobeError, pattern::FittingSkin, surface::RaySurface,
    tailor::make_material_binding,
};
use ashlar_people::{BakedMesh, BodyRegion, BodyRegionMask};
use glam::{Mat3, Quat, Vec2, Vec3, vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Oval links and a faceted stone in a raised setting.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Necklace {
    /// Metal of both chain and setting.
    pub metal: Alloy,
    /// Centre link below the base of the collar, in millimetres at 1.75 m.
    pub drop_mm: f32,
    /// Height of the oval stone in millimetres.
    pub stone_mm: f32,
    /// Linear colour of the crystal.
    pub stone: [f32; 3],
}

const SAMPLES: usize = 96;
const STEP: f32 = TAU / SAMPLES as f32;

// Cast up and out, from within the neck. A horizontal ray would miss
// the sloping shoulder entirely on some frames.
fn path(
    profile: &BodyProfile<'_>,
    cloth: &[BakedMesh],
    drop: f32,
) -> Result<[Vec3; SAMPLES], WardrobeError> {
    let ray = RaySurface::new(profile, coverage());
    let garment: Vec<_> = cloth.iter().map(RaySurface::from_mesh).collect();
    let neck = profile.bone_pos(&["neck_01", "neck"], vec3(0., 0.83, 0.));
    let scale = profile.height / 1.75;
    let mut points = [Vec3::ZERO; SAMPLES];
    for (index, point) in points.iter_mut().enumerate() {
        let (side, front) = (STEP * index as f32).sin_cos();
        let height = 0.034 - (0.034 + drop) * front.max(0.).powi(3);
        let slope = 0.68 - 0.53 * front.max(0.);
        let start = vec3(
            0.,
            profile.collar_y() + (height - 0.064 * slope) * scale,
            neck.z,
        );
        let dir = vec3(side, slope, front).normalize();
        let limit = 0.162 * scale;
        let depth = std::iter::once(&ray)
            .chain(&garment)
            .filter_map(|surface| surface.reach(start, dir, limit))
            .max_by(f32::total_cmp)
            .ok_or(WardrobeError::Jewellery(
                "could not trace the chain around this collar",
            ))?;
        // Allow for the width of the alternating links on the cords
        // of the neck as the wearer bends forward. Close back in at
        // the centre so the setting can rest against the chest.
        let ease = (side.abs() / 0.27).clamp(0., 1.);
        *point = start + dir * (depth + 0.0038 + 0.0021 * ease * ease * (3. - 2. * ease));
    }
    // Let the chain bridge hollows on either side of the throat.
    for _ in 0..6 {
        let prev = points;
        for (i, point) in points.iter_mut().enumerate() {
            let mid = prev[(i + SAMPLES - 1) % SAMPLES].midpoint(prev[(i + 1) % SAMPLES]);
            let (side, front) = (i as f32 * STEP).sin_cos();
            let outward = vec3(side, 0.64, front).normalize();
            let shift = mid - *point;
            *point += (shift - outward * shift.dot(outward).min(0.)) * 0.57;
        }
    }
    Ok(points)
}

fn coverage() -> BodyRegionMask {
    BodyRegionMask::TORSO
        .with(BodyRegion::ShoulderL)
        .with(BodyRegion::ShoulderR)
        .with(BodyRegion::Neck)
}

impl Necklace {
    pub(super) fn fit(
        self,
        profile: &BodyProfile<'_>,
        cloth: &[BakedMesh],
    ) -> Result<[BakedMesh; 2], WardrobeError> {
        if !(18.0..=122.).contains(&self.drop_mm)
            || !(8.0..=34.).contains(&self.stone_mm)
            || self.stone.iter().any(|v| !(0.0..=1.).contains(v))
        {
            return Err(WardrobeError::Jewellery(
                "invalid necklace length, stone height or colour",
            ));
        }
        let points = path(profile, cloth, self.drop_mm * 0.001)?;
        let mut lengths = [0.; SAMPLES + 1];
        for i in 0..SAMPLES {
            lengths[i + 1] = lengths[i] + points[i].distance(points[(i + 1) % SAMPLES]);
        }
        let length = lengths[SAMPLES];
        if !(0.16..=1.35).contains(&length) {
            return Err(WardrobeError::Jewellery(
                "cannot form a closed chain of this length",
            ));
        }
        let sample = |distance: f32| {
            let at = distance.rem_euclid(length);
            let i = lengths
                .partition_point(|d| *d <= at)
                .saturating_sub(1)
                .min(SAMPLES - 1);
            let along = (at - lengths[i]) / (lengths[i + 1] - lengths[i]).max(1e-6);
            points[i].lerp(points[(i + 1) % SAMPLES], along)
        };
        // An even count closes the alternating lays at the clasp.
        let count = 2 * (length / 0.012).round() as usize;
        let pitch = length / count as f32;
        let skin = FittingSkin::body(profile, coverage());
        let mut bench = Bench {
            pin: PanelVertex::rigid(points[0], 0),
            frame: Quat::IDENTITY,
            scale: 1.,
            mesh: PanelMesh::default(),
        };
        for index in 0..count {
            let at = index as f32 * pitch;
            let tangent =
                (sample(at + pitch * 0.52) - sample(at - pitch * 0.52)).normalize_or(Vec3::X);
            let (side, front) = (index as f32 * TAU / count as f32).sin_cos();
            let normal = vec3(side, 0.55, front);
            let up = normal.cross(tangent).normalize_or(Vec3::Y);
            let basis = Mat3::from_cols(tangent, up, tangent.cross(up));
            let lay = if index % 2 == 0 { -0.71 } else { 0.71 };
            bench.pin.p = sample(at);
            skin.fit(
                &mut bench.pin,
                0.0035 + 0.0015 * (side.abs() / 0.29).min(1.),
                1.,
            );
            bench.frame = Quat::from_mat3(&basis) * Quat::from_rotation_x(lay);
            bench.link(pitch * 500. + 1.04);
        }
        bench.pin.p = points[0];
        skin.fit(&mut bench.pin, 0.0035, 1.);
        // The setting and bail are one rigid unit hanging from the lowest link.
        bench.scale = self.stone_mm / 22.;
        bench.frame = hang(&bench, profile, cloth)?;
        bench.bezel(vec3(0., -3., 1.), 2.45, 4., 1.08);
        bench.bezel(vec3(0., -19., 2.), 9., 12., 1.6);
        bench.bezel(vec3(0., -19., 3.9), 8., 10.9, 0.84);
        for i in 0..20 {
            let (side, up) = (i as f32 * TAU / 20.).sin_cos();
            bench.bead(vec3(9.8 * side, 12.9 * up - 19., 3.), Vec3::splat(1.18), 0.);
        }
        let gem = self.gem(&bench);
        Ok([bench.finish("jewellery_chain", self.metal.binding()), gem])
    }

    // Each side of the crown has a separate normal. Use the UVs to
    // distinguish the crown facets from the deeper red of the table.
    fn gem(self, bench: &Bench) -> BakedMesh {
        const SIDES: usize = 12;
        let mut mesh = PanelMesh::default();
        let point = |amount: f32, radius: f32, depth: f32| {
            let (sine, cosine) = (TAU * amount).sin_cos();
            let local = vec3(cosine * radius * 8.35, -19. + sine * radius * 11.36, depth);
            PanelVertex {
                p: bench.pin.p + bench.frame * (local * (0.001 * bench.scale)),
                ..bench.pin
            }
        };
        for i in 0..SIDES {
            let from = i as f32 / SIDES as f32;
            let to = (i + 1) as f32 / SIDES as f32;
            let shine = if i % 2 == 0 { 0.83 } else { 0.42 };
            let vertex = |row: (f32, f32, f32), t| (point(t, row.0, row.1), Vec2::new(t, row.2));
            let inside = (0.58, 7.1, 0.46);
            let edge = (1., 3.8, shine);
            for (outer, inner) in [((0.89, 1.6, 0.2), edge), (edge, inside)] {
                let ids =
                    [(outer, from), (outer, to), (inner, to), (inner, from)].map(|(row, t)| {
                        let (p, uv) = vertex(row, t);
                        mesh.vertex(p, uv)
                    });
                mesh.quad(ids, false);
            }
            let ids = [
                (inside, from),
                (inside, to),
                ((0., 7.1, 0.17), from.midpoint(to)),
            ]
            .map(|(row, t)| {
                let (p, uv) = vertex(row, t);
                mesh.vertex(p, uv)
            });
            mesh.triangle(ids);
        }
        mesh.finish(
            "jewellery_stone".into(),
            make_material_binding("jewel:cut_stone", self.stone, None, 0.08, 0.14, 0.),
        )
    }
}

// Tilt the setting about the lowest link until the first point of
// its rear rim touches the support. A tangent to the neck at the bail
// alone can leave the lower edge standing well clear of the skin.
fn hang(
    bench: &Bench,
    profile: &BodyProfile<'_>,
    cloth: &[BakedMesh],
) -> Result<Quat, WardrobeError> {
    let body = RaySurface::new(profile, coverage());
    let garment: Vec<_> = cloth.iter().map(RaySurface::from_mesh).collect();
    let gap = |angle: f32| {
        let turn = Quat::from_rotation_x(angle);
        (0..12)
            .filter_map(|i| {
                let (side, up) = (i as f32 * TAU / 12.).sin_cos();
                let rim = bench.pin.p
                    + turn * (vec3(9. * side, -19. + 12. * up, 0.4) * (0.001 * bench.scale));
                let start = rim - Vec3::Z * 0.09;
                let outer = std::iter::once(&body)
                    .chain(&garment)
                    .filter_map(|s| s.reach(start, Vec3::Z, 0.15))
                    .max_by(f32::total_cmp)?;
                Some(0.09 - outer)
            })
            .min_by(f32::total_cmp)
    };
    let mut up = -0.99;
    let mut down = 0.54;
    for _ in 0..10 {
        let mid = f32::midpoint(up, down);
        let clearance = gap(mid).ok_or(WardrobeError::Jewellery("pendant has no support"))?;
        if clearance > 0.0022 {
            up = mid;
        } else {
            down = mid;
        }
    }
    if !gap(up).is_some_and(|distance| (0.001..0.006).contains(&distance)) {
        return Err(WardrobeError::Jewellery(
            "pendant cannot sit flat here, change the drop",
        ));
    }
    Ok(Quat::from_rotation_x(up))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EquipmentLoadout, Jewellery, OutfitPreset, assemble_wardrobe};
    use ashlar_people::{CharacterSpec, build_synthetic_pack};

    #[test]
    fn a_chain_and_setting_are_fitted_together_only_on_request() {
        let pack = build_synthetic_pack();
        let spec = CharacterSpec::default();
        let make = |cut: OutfitPreset, drop_mm| {
            let mut wardrobe = cut.build();
            wardrobe.jewellery = Some(Jewellery {
                necklace: Some(Necklace {
                    metal: Alloy::Gold,
                    drop_mm,
                    stone_mm: 21.,
                    stone: [0.19, 0.012, 0.021],
                }),
                ..Jewellery::default()
            });
            assemble_wardrobe(&pack, &spec, &wardrobe, &EquipmentLoadout::default())
        };
        assert!(make(OutfitPreset::SlipDress, -1.).is_err());
        let dressed = make(OutfitPreset::SlipDress, 58.).expect("necklace fitted");
        let mut fitted = 0;
        for piece in dressed
            .skinned_equipment
            .iter()
            .filter(|piece| piece.name.starts_with("jewellery_"))
        {
            assert!(piece.positions.iter().all(|p| p.is_finite()));
            assert!(piece.normals.iter().all(|v| v.is_finite()));
            assert!(
                piece
                    .joint_weights
                    .iter()
                    .all(|row| (row.iter().sum::<f32>() - 1.).abs() < 1e-5)
            );
            assert!(
                piece
                    .joint_indices
                    .iter()
                    .flatten()
                    .all(|i| usize::from(*i) < dressed.character.skeleton.bones.len())
            );
            fitted += 1;
        }
        assert_eq!(fitted, 2);
    }
}
