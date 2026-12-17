//! Shoulder plates fitted over the upper arm and its sleeve.

use std::f32::consts::{PI, TAU};

use ashlar_people::{
    BakedMesh, BodyRegion, MaterialBinding, MaterialParam, compute_mikktspace_tangents,
    compute_smooth_normals,
};
use glam::{FloatExt, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{BodyProfile, surface::RaySurface, tailor::push_medallion};

/// Shoulder that carries a guard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShoulderSide {
    /// Character's left shoulder.
    Left,
    /// Character's right shoulder.
    Right,
}

/// A shoulder cap with overlapping plates extending towards the elbow.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PauldronPattern {
    /// Furthest edge along the shoulder-to-elbow line, as a fraction from 0.25 to 0.80.
    pub reach: f32,
    /// Fraction of each lower plate covered by the plate above it, from 0.12 to 0.60.
    pub overlap: f32,
    /// Number of plates below the cap, from one to five.
    pub lames: u8,
}

impl PauldronPattern {
    /// Short cap with one plate over the deltoid.
    pub const fn compact() -> Self {
        Self {
            reach: 0.36,
            overlap: 0.24,
            lames: 1,
        }
    }

    /// Long guard with three overlapping plates down the upper arm.
    pub const fn heavy() -> Self {
        Self {
            reach: 0.68,
            overlap: 0.38,
            lames: 3,
        }
    }

    /// Build the plates and their upper-arm strap, in that order. Pass the finished sleeve mesh when layering over clothing.
    /// The skin allowance in metres sets a minimum clearance beneath the plates.
    pub fn build(
        self,
        profile: &BodyProfile<'_>,
        side: ShoulderSide,
        under_clearance_m: f32,
        sleeve: Option<&BakedMesh>,
        metal: MaterialBinding,
        leather: MaterialBinding,
    ) -> [BakedMesh; 2] {
        let fit = ShoulderFit::measure(profile, side, under_clearance_m, sleeve);
        let reach = if self.reach.is_finite() {
            self.reach.clamp(0.25, 0.80)
        } else {
            Self::heavy().reach
        };
        let overlap = if self.overlap.is_finite() {
            self.overlap.clamp(0.12, 0.60)
        } else {
            Self::heavy().overlap
        };
        let lames = usize::from(self.lames.clamp(1, 5));
        let mut mesh = Plates::default();
        let cap_end = 0.17_f32.min(0.44 * reach);
        let pitch = (reach - cap_end) / lames as f32;
        for plate in 0..=lames {
            let end = cap_end + plate as f32 * pitch;
            let start = if plate == 0 {
                -0.26
            } else {
                (end - pitch / (1.0 - overlap)).max(-0.23)
            };
            let depth = (0.005 + (lames - plate) as f32 * 0.0038) * fit.scale;
            // The cap follows the collarbone. The lower plates travel with the sleeve.
            let clavicle = if plate == 0 {
                0.06
            } else {
                0.025 * (1.0 - plate as f32 / lames as f32)
            };
            mesh.plate(&fit, start, end, depth, clavicle, plate == 0);
        }
        let strap = Plates::strap(&fit, (reach - 0.26 * pitch / (1.0 - overlap)).max(cap_end));
        let (plate_name, strap_name) = match side {
            ShoulderSide::Left => ("plate_pauldron_l", "pauldron_strap_l"),
            ShoulderSide::Right => ("plate_pauldron_r", "pauldron_strap_r"),
        };
        [
            mesh.finish(plate_name, metal),
            strap.finish(strap_name, leather),
        ]
    }
}

// Radial measurements on sections perpendicular to the fitted upper arm.
const SECTIONS: usize = 16;
const ANGLES: usize = 33;
const MIN_RUN: f32 = -0.28;
const MAX_RUN: f32 = 0.82;
const WRAP: f32 = 1.98;

struct ShoulderFit {
    pivot: Vec3,
    arm: Vec3,
    outward: Vec3,
    forward: Vec3,
    scale: f32,
    sign: f32,
    joints: [u16; 4],
    radii: [[f32; ANGLES]; SECTIONS],
}

impl ShoulderFit {
    fn measure(
        profile: &BodyProfile<'_>,
        side: ShoulderSide,
        allowance: f32,
        sleeve: Option<&BakedMesh>,
    ) -> Self {
        let (sign, shoulder, elbow, clavicle, region, arm_region) = match side {
            ShoulderSide::Left => (
                1.0,
                "upperarm_l",
                ["lowerarm_l", "forearm_l"],
                "clavicle_l",
                BodyRegion::ShoulderL,
                BodyRegion::UpperArmL,
            ),
            ShoulderSide::Right => (
                -1.0,
                "upperarm_r",
                ["lowerarm_r", "forearm_r"],
                "clavicle_r",
                BodyRegion::ShoulderR,
                BodyRegion::UpperArmR,
            ),
        };
        let pivot = profile.bone_pos(&[shoulder], Vec3::new(0.12 * sign, 0.80, 0.0));
        let arm = profile.bone_pos(&elbow, Vec3::new(0.23 * sign, 0.68, 0.0)) - pivot;
        let axis = arm.normalize_or(Vec3::NEG_Y);
        let outward = (Vec3::Y - axis * axis.y).normalize_or(Vec3::X * sign);
        let forward = axis.cross(outward) * sign;
        let joint = profile.bone(&[shoulder]);
        let mut fit = Self {
            pivot,
            arm,
            outward,
            forward,
            sign,
            scale: profile.height / 1.75,
            joints: [
                joint,
                profile.skeleton.find_standard(clavicle).unwrap_or(joint),
                0,
                0,
            ],
            radii: [[0.0; ANGLES]; SECTIONS],
        };
        let skin = RaySurface::new(profile, region.bit().with(arm_region));
        let cloth = sleeve.map(RaySurface::from_mesh);
        for row in 0..SECTIONS {
            let run = MIN_RUN.lerp(MAX_RUN, row as f32 / (SECTIONS - 1) as f32);
            let center = pivot + arm * run;
            for col in 0..ANGLES {
                let angle = PI * (2.0 * col as f32 / (ANGLES - 1) as f32 - 1.0);
                let dir = fit.radial(angle);
                let limit = 0.17 * fit.scale;
                let radius =
                    skin.radius(center, dir, limit).unwrap_or(0.053 * fit.scale) + allowance;
                let padded = cloth
                    .as_ref()
                    .and_then(|s| s.radius(center, dir, limit))
                    .unwrap_or(0.0);
                fit.radii[row][col] = radius.max(padded) + 0.005 * fit.scale;
            }
        }
        fit
    }

    fn radial(&self, angle: f32) -> Vec3 {
        let (front, side) = angle.sin_cos();
        self.outward * side + self.forward * front
    }

    fn point(&self, run: f32, angle: f32, depth: f32) -> Vec3 {
        let row = ((run - MIN_RUN) / (MAX_RUN - MIN_RUN)).clamp(0., 1.) * (SECTIONS - 1) as f32;
        let col = ((angle + PI).rem_euclid(TAU) / TAU) * (ANGLES - 1) as f32;
        let i = (row as usize).min(SECTIONS - 2);
        let j = (col as usize).min(ANGLES - 2);
        let radius_at = |r: usize| self.radii[r][j].lerp(self.radii[r][j + 1], col - j as f32);
        let radius = radius_at(i).lerp(radius_at(i + 1), row - i as f32);
        self.pivot + self.arm * run + self.radial(angle) * (radius + depth)
    }
}

#[derive(Default)]
struct Plates {
    positions: Vec<Vec3>,
    uvs: Vec<Vec2>,
    indices: Vec<u32>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
}

impl Plates {
    fn plate(
        &mut self,
        fit: &ShoulderFit,
        start: f32,
        end: f32,
        depth: f32,
        clavicle: f32,
        cap: bool,
    ) {
        const COLS: usize = 32;
        const ROWS: usize = 9;
        let first = self.positions.len() as u32;
        let surface = |u: f32, v: f32, offset: f32| {
            let wing = 2.0 * u - 1.0;
            let sweep = if cap { 0.27 * (1.0 - v).powi(2) } else { 0.0 };
            let angle = (WRAP - sweep) * wing;
            let edge = wing.abs().powf(2.4);
            // The upper edge clears the collar. The front corner sweeps back from the armpit.
            let outline = |run: f32| run + edge * (0.04 - 0.34 * run) - 0.04 * wing * wing.abs();
            let run = outline(start).lerp(outline(end), v);
            let fullness = if cap {
                0.008 * (v * PI).sin() * (1.0 - edge)
            } else {
                0.0
            };
            fit.point(run, angle, depth + offset + fullness * fit.scale)
        };
        let index = |row: usize, col: usize| first + (row * (COLS + 1) + col) as u32;
        for row in 0..=ROWS {
            let v = row as f32 / ROWS as f32;
            for col in 0..=COLS {
                let u = col as f32 / COLS as f32;
                let lip = if row == ROWS { 0.0015 * fit.scale } else { 0.0 };
                self.positions.push(surface(u, v, lip));
                let texture_v = if cap {
                    0.12 + 0.85 * v
                } else {
                    0.15 + 0.69 * v
                };
                self.uvs.push(Vec2::new(u, texture_v));
                if row > 0 && col > 0 {
                    self.quad(
                        [
                            index(row - 1, col - 1),
                            index(row - 1, col),
                            index(row, col),
                            index(row, col - 1),
                        ],
                        fit.sign,
                    );
                }
            }
        }
        // One continuous return around the perimeter gives each plate a visible cut edge.
        let rim = (0..COLS)
            .map(|col| (0, col))
            .chain((0..ROWS).map(|row| (row, COLS)))
            .chain((1..=COLS).rev().map(|col| (ROWS, col)))
            .chain((1..=ROWS).rev().map(|row| (row, 0)));
        let inner = self.positions.len() as u32;
        let count = (2 * (ROWS + COLS)) as u32;
        for (i, ((row, col), (next_row, next_col))) in
            rim.clone().zip(rim.cycle().skip(1)).enumerate()
        {
            let u = col as f32 / COLS as f32;
            let v = row as f32 / ROWS as f32;
            self.positions.push(surface(u, v, -0.0028 * fit.scale));
            self.uvs
                .push(self.uvs[index(row, col) as usize] + Vec2::splat(0.006));
            self.quad(
                [
                    index(next_row, next_col),
                    index(row, col),
                    inner + i as u32,
                    inner + (i as u32 + 1) % count,
                ],
                fit.sign,
            );
        }
        for u in [0.12, 0.88] {
            let center = surface(u, 0.74, 0.0);
            push_medallion(
                &mut self.positions,
                &mut self.uvs,
                &mut self.indices,
                center,
                fit.radial(WRAP * (2.0 * u - 1.0)),
                0.004 * fit.scale,
                0.0025 * fit.scale,
            );
        }
        self.joints.resize(self.positions.len(), fit.joints);
        self.weights
            .resize(self.positions.len(), [1.0 - clavicle, clavicle, 0., 0.]);
    }

    fn quad(&mut self, [a, b, c, d]: [u32; 4], sign: f32) {
        if sign > 0.0 {
            self.indices.extend([a, b, c, a, c, d]);
        } else {
            self.indices.extend([a, c, b, a, d, c]);
        }
    }

    fn strap(fit: &ShoulderFit, run: f32) -> Self {
        const COLS: u32 = 24;
        let mut mesh = Self::default();
        let half = 0.008 * fit.scale / fit.arm.length().max(0.1);
        // The strap disappears under the outer plate on either side of the sleeve.
        let end_angle = 1.60;
        for (row, (along, depth)) in [
            (-half, -0.004),
            (-half, -0.001),
            (half, -0.001),
            (half, -0.004),
        ]
        .into_iter()
        .enumerate()
        {
            for col in 0..=COLS {
                let u = col as f32 / COLS as f32;
                let angle = end_angle + u * (TAU - 2.0 * end_angle);
                let arch = (PI * u).sin();
                let edge = run + 0.04 - 0.34 * run - 0.04 * angle.sin();
                // Pass below the armpit where the sleeve separates from the torso.
                let station = edge + (0.47 - edge).max(0.0) * arch + along;
                let center = fit.pivot + fit.arm * station;
                let radius = center.distance(fit.point(station, angle, 0.0));
                // Ignore a ray exiting the rib cage on the inside of a short sleeve.
                let forward = center.distance(fit.point(station, PI * 0.5, 0.0));
                let back = center.distance(fit.point(station, -PI * 0.5, 0.0));
                mesh.positions.push(
                    center
                        + fit.radial(angle) * (radius.min(forward.max(back)) + depth * fit.scale),
                );
                mesh.uvs.push(Vec2::new(u, row as f32 / 3.0));
                if row > 0 && col > 0 {
                    let id = row as u32 * (COLS + 1) + col;
                    mesh.quad([id - COLS - 2, id - COLS - 1, id, id - 1], fit.sign);
                }
            }
        }
        mesh.joints.resize(mesh.positions.len(), fit.joints);
        mesh.weights.resize(mesh.positions.len(), [1., 0., 0., 0.]);
        mesh
    }

    fn finish(self, name: &str, material: MaterialBinding) -> BakedMesh {
        let normals = compute_smooth_normals(&self.positions, &self.indices);
        let tangents =
            compute_mikktspace_tangents(&self.positions, &normals, &self.uvs, &self.indices);
        BakedMesh {
            name: name.into(),
            positions: self.positions,
            uvs: self.uvs,
            indices: self.indices,
            normals,
            tangents,
            joint_indices: self.joints,
            joint_weights: self.weights,
            morph_targets: Vec::new(),
            material: material.with_param("double_sided", MaterialParam::Bool(true)),
            colors: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EquipmentLoadout, OutfitPreset, assemble_wardrobe};
    use ashlar_people::{CharacterSpec, build_synthetic_pack};

    #[test]
    fn guard_controls_set_coverage_and_overlap_on_either_arm() {
        let pack = build_synthetic_pack();
        let wardrobe = OutfitPreset::Paladin.build();
        let dressed = assemble_wardrobe(
            &pack,
            &CharacterSpec::default(),
            &wardrobe,
            &EquipmentLoadout::default(),
        )
        .expect("paladin");
        let profile = BodyProfile::build(
            &pack.mesh,
            &dressed.character.deformed_canonical_positions,
            &dressed.character.skeleton,
        );
        let sleeve = dressed
            .skinned_equipment
            .iter()
            .find(|m| m.name == "quilted_gambeson_upper")
            .expect("sleeve");
        // The chest region reaches into the open collar on the canonical mesh.
        assert!(!dressed.character.hidden_regions.contains(BodyRegion::Chest));
        assert!(
            dressed
                .character
                .hidden_regions
                .contains(BodyRegion::UpperArmL)
        );
        assert!(!dressed.character.hidden_regions.contains(BodyRegion::Neck));
        for side in [ShoulderSide::Left, ShoulderSide::Right] {
            let fit = ShoulderFit::measure(&profile, side, 0.019, Some(sleeve));
            // A thicker sleeve moves the shell out while preserving its reach and outline.
            let mut padded = sleeve.clone();
            let axis = fit.arm.normalize();
            for pt in &mut padded.positions {
                let delta = *pt - fit.pivot;
                *pt += 1.2 * (delta - axis * delta.dot(axis));
            }
            let padded_fit = ShoulderFit::measure(&profile, side, 0.019, Some(&padded));
            let outer =
                |shell: &ShoulderFit| (shell.point(0.5, 0.0, 0.0) - shell.pivot).dot(shell.outward);
            assert!(
                outer(&padded_fit) > outer(&fit) + 0.005,
                "{side:?}: {} to {}, scale {}",
                outer(&fit),
                outer(&padded_fit),
                fit.scale
            );
            let generate = |cut: PauldronPattern| {
                cut.build(
                    &profile,
                    side,
                    0.019,
                    Some(sleeve),
                    sleeve.material.clone(),
                    sleeve.material.clone(),
                )
            };
            let [heavy, strap] = generate(PauldronPattern::heavy());
            let [compact, _] = generate(PauldronPattern::compact());
            let [custom, _] = generate(PauldronPattern {
                overlap: 0.55,
                ..PauldronPattern::heavy()
            });
            let station = |p: Vec3| (p - fit.pivot).dot(fit.arm) / fit.arm.length_squared();
            let last_plate = |mesh: &BakedMesh| {
                mesh.positions
                    .iter()
                    .zip(&mesh.joint_weights)
                    .filter(|(_, w)| w[1] == 0.0)
                    .map(|(&p, _)| station(p))
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), r| {
                        (low.min(r), high.max(r))
                    })
            };
            let (start, end) = last_plate(&heavy);
            let (custom_start, custom_end) = last_plate(&custom);
            assert!((end - 0.68).abs() < 0.015 && (last_plate(&compact).1 - 0.36).abs() < 0.015);
            assert!(custom_start < start - 0.035 && (end - custom_end).abs() < 0.005);
            assert!(compact.indices.len() < heavy.indices.len());
            for mesh in [&heavy, &compact, &strap] {
                assert!(mesh.joint_indices.iter().all(|ids| ids[0] == fit.joints[0]));
                assert!(mesh.normals.iter().all(|n| n.is_normalized()));
                assert!(mesh.tangents.iter().all(|t| t.is_finite()));
                for tri in mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = tri.map(|i| mesh.positions[i as usize]);
                    assert!(
                        (b - a).cross(c - a).length_squared() > 1e-20,
                        "collapsed face on {}",
                        mesh.name
                    );
                }
            }
        }
    }
}
