//! Soft felt hats fitted to the scalp.

use std::f32::consts::TAU;

use ashlar_people::{HairClipMode, HatOpening};
use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::{
    PanelMesh, PanelVertex, TailoredOutput,
    tailor::make_material_binding,
    wardrobe::{EquipmentBuildContext, EquipmentPartBuilder},
};

/// Brim and crown dimensions in metres at a stature of 1.75 m.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrimHatPattern {
    /// Distance the brim extends beyond the crown.
    pub brim_m: f32,
    /// Height above the hat band.
    pub crown_m: f32,
    /// Sideways bend towards the crown tip.
    pub bend_m: f32,
    /// Linear RGB colour of the felt.
    pub felt: [f32; 3],
}

impl Default for BrimHatPattern {
    fn default() -> Self {
        Self {
            brim_m: 0.100,
            crown_m: 0.190,
            bend_m: -0.060,
            felt: [0.13, 0.104, 0.052],
        }
    }
}

pub(crate) struct HatBuilder;

impl EquipmentPartBuilder for HatBuilder {
    fn hair_mode(&self) -> HairClipMode {
        HairClipMode::UnderBrim
    }

    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
        let profile = ctx.profile;
        let hat = ctx.wardrobe.hat.unwrap_or_default();
        let Some(opening) = HatOpening::measure(profile.canonical, profile.deformed) else {
            return TailoredOutput::default();
        };
        let scale = profile.height / 1.75;
        let center = opening.center;
        let [rx, rz] = opening.radii.to_array();
        let brim = scale * hat.brim_m.clamp(0.025, 0.18);
        let height = scale * hat.crown_m.clamp(0.12, 0.36);
        let tip_offset = scale * hat.bend_m.clamp(-0.16, 0.16);
        let joint = profile.bone(&["head", "neck_01"]);
        let crown = |u: f32, t: f32, offset: f32| {
            let angle = u * TAU;
            let taper = (1. - t.powf(1.45)).max(0.).powf(0.57);
            let crease =
                scale * 0.004 * (angle * 5. + t * 8.).cos() * (t * std::f32::consts::PI).sin();
            PanelVertex::rigid(
                center
                    + Vec3::new(
                        (rx * taper + offset + crease) * angle.sin() + tip_offset * t.powi(2),
                        height * t,
                        (rz * taper + offset + crease) * angle.cos() - 0.02 * scale * t.powi(2),
                    ),
                joint,
            )
        };
        let mut felt = PanelMesh::default();
        felt.grid(72, 18, false, |u, v| crown(u, v, 0.));
        // Turn the outer edge under itself to give the silhouette a rolled rim.
        felt.grid(72, 10, true, |u, v| {
            let a = u * TAU;
            let reach = (v / 0.9).min(1.);
            let r = brim * reach * (1. + 0.055 * (3. * a + 0.5).sin());
            let droop =
                brim * reach.powf(1.55) * (-0.29 + 0.22 * (2. * a + 0.7).cos() + 0.11 * a.sin());
            PanelVertex::rigid(
                center
                    + Vec3::new(
                        (rx + r) * a.sin(),
                        droop - (v - 0.9).max(0.) * 0.036 * scale,
                        (rz + r) * a.cos(),
                    ),
                joint,
            )
        });
        let mut band = PanelMesh::default();
        band.grid(72, 4, false, |u, v| {
            crown(u, (0.005 + 0.024 * v) * scale / height, 0.002 * scale)
        });
        let w = ctx.wardrobe;
        TailoredOutput {
            meshes: vec![
                felt.finish(
                    "brim_hat".into(),
                    make_material_binding("cloth:wool", hat.felt, None, 0., 0.95, w.wear),
                ),
                band.finish(
                    "hat_band".into(),
                    make_material_binding("leather:cured", w.leather_tint, None, 0., 0.72, w.wear),
                ),
            ],
            cloth: vec![],
        }
    }
}
