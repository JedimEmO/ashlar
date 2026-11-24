//! Waist lames and suspended thigh plates fitted to a cuirass and skirt.

use std::f32::consts::{PI, TAU};

use ashlar_people::{BakedMesh, BodyRegionMask, MaterialBinding};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{BodyProfile, PanelMesh, PanelVertex, band::BandFit, tailor::Section};

/// Dimensions of the waist and thigh plates, in metres at 1.75 m stature.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FauldPattern {
    /// Drop from the waist to the bottom of the overlapping bands (0.06 to 0.18 m).
    pub drop_m: f32,
    /// Length of the suspended plates at the front of each thigh (0 to 0.25 m).
    pub tasset_m: f32,
    /// Number of overlapping waist bands (one to five).
    pub lames: u8,
}

impl Default for FauldPattern {
    fn default() -> Self {
        Self {
            drop_m: 0.115,
            tasset_m: 0.16,
            lames: 3,
        }
    }
}

impl FauldPattern {
    /// Fit waist bands to the bottom of the cuirass and place paired tassets over the skirt.
    #[allow(clippy::too_many_lines)]
    pub fn build(
        self,
        profile: &BodyProfile<'_>,
        cuirass: &BakedMesh,
        skirt: Option<&BakedMesh>,
        metal: MaterialBinding,
        leather: MaterialBinding,
    ) -> Vec<BakedMesh> {
        const LEVELS: usize = 8;
        let scale = profile.height / 1.75;
        let waist = profile.waist_y();
        let top = waist + 0.012 * scale;
        let drop = self.drop_m.clamp(0.06, 0.18) * scale;
        let length = self.tasset_m.clamp(0., 0.25) * scale;
        let lames = self.lames.clamp(1, 5);
        let pelvis = profile.bone(&["pelvis", "hips"]);
        let throat = BandFit::measure(cuirass, waist, top, 48, 0.001 * scale);
        let seat_y = top - drop - length * 0.45;
        let seat = Section::from_regions(profile, seat_y, BodyRegionMask::UPPER_LEGS);
        let hip = skirt.and_then(|mesh| {
            BandFit::measure(
                mesh,
                seat_y - 0.016 * scale,
                seat_y + 0.016 * scale,
                48,
                0.006 * scale,
            )
        });
        // Keep the skirt under the tassets even when the hem is wider than the seat.
        let bands: [_; LEVELS] = std::array::from_fn(|i| {
            let y = top - (drop + length) * i as f32 / (LEVELS - 1) as f32;
            skirt.and_then(|mesh| {
                BandFit::measure(
                    mesh,
                    y - 0.009 * scale,
                    y + 0.009 * scale,
                    48,
                    0.007 * scale,
                )
            })
        });
        let point = |theta: f32, down: f32, pad: f32| {
            let y = top - down;
            let radial = Vec3::new(theta.sin(), 0., theta.cos());
            let base = throat.as_ref().map_or_else(
                || profile.torso_convex_point(waist, theta, 0.016 * scale).0,
                |band| band.point(theta, waist, 0.),
            );
            let mut outer = seat.point(theta, 0.025 * scale);
            if let Some(band) = &hip {
                outer = band.enclose(outer, seat.center_z);
            }
            let t = (down / (top - seat_y)).clamp(0., 1.);
            let mut p = base.lerp(outer, t * (2. - t));
            p.y = y;
            let level = (down / (drop + length)).clamp(0., 1.) * (LEVELS - 1) as f32;
            let lo = (level as usize).min(LEVELS - 2);
            let envelope = |i: usize| {
                bands[i]
                    .as_ref()
                    .map_or(p, |band| band.enclose(p, seat.center_z))
            };
            envelope(lo).lerp(envelope(lo + 1), level - lo as f32) + radial * pad
        };
        let mut steel = PanelMesh::default();
        let mut straps = PanelMesh::default();
        let pitch = drop / f32::from(lames);
        for i in 0..lames {
            let index = f32::from(i);
            steel.patch(64, 8, true, |u, v| {
                let theta = PI + TAU * u;
                let (run, lip) = plate_edge(v, scale);
                let down = (index + run * 1.24 - 0.16) * pitch
                    + (0.010 * theta.sin().powi(2) - 0.012 * theta.cos().max(0.).powi(5))
                        * scale
                        * (index + run)
                        / f32::from(lames);
                let offset = (f32::from(lames) - index) * 0.0026 * scale + lip;
                (
                    PanelVertex::rigid(point(theta, down, offset), pelvis),
                    Vec2::new(u * 2., 0.13 + run * 0.77),
                )
            });
        }
        if length > 0. {
            for (sign, names) in [
                (-1., ["thigh_r", "upperleg_r"]),
                (1., ["thigh_l", "upperleg_l"]),
            ] {
                let thigh = profile.bone(&names);
                let mount = |p, swing| PanelVertex {
                    p,
                    joints: [pelvis, thigh, 0, 0],
                    weights: [1. - swing, swing, 0., 0.],
                };
                for i in 0..3 {
                    steel.patch(24, 8, sign > 0., |u, v| {
                        let (run, lip) = plate_edge(v, scale);
                        let t = (i as f32 + 1.22 * run) / 3.22;
                        let wing = 2. * u - 1.;
                        let theta = sign * (0.91 + wing * (0.53 - 0.08 * t));
                        let rounded = 1. - 0.25 * wing.abs().powi(3);
                        let down = drop - 0.005 * scale + length * t * rounded;
                        let ridge = (1. - wing.abs()).powi(2) * 0.008 * scale;
                        let p = point(
                            theta,
                            down,
                            (0.012 - i as f32 * 0.003) * scale + ridge + lip,
                        );
                        (
                            mount(p, 0.34 + 0.14 * i as f32),
                            Vec2::new(u, 0.12 + run * 0.76),
                        )
                    });
                }
                for angle in [0.64, 1.19] {
                    straps.grid(4, 5, sign > 0., |u, v| {
                        let theta = sign * (angle + (u - 0.5) * 0.105);
                        let down = drop + (v - 0.54) * 0.041 * scale;
                        mount(
                            point(theta, down, (0.015 + 0.002 * (PI * u).sin()) * scale),
                            0.20 + 0.14 * v,
                        )
                    });
                }
            }
        }
        let mut meshes = vec![steel.finish("plate_faulds".into(), metal)];
        if length > 0. {
            meshes.push(straps.finish("tasset_hangers".into(), leather));
        }
        meshes
    }
}

// Return rows and a small rolled lip at the lower edge of each plate.
fn plate_edge(v: f32, scale: f32) -> (f32, f32) {
    let run = ((v - 0.125) / 0.75).clamp(0., 1.);
    let lip = if v <= 0. || v >= 1. {
        -0.003
    } else if v >= 0.875 {
        0.0016
    } else {
        0.
    };
    (run, lip * scale)
}
