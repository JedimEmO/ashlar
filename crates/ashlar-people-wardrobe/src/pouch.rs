//! A gusseted leather pouch suspended from a finished belt.

use std::f32::consts::{PI, TAU};

use ashlar_people::{BakedMesh, MaterialBinding};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    BodyProfile, PanelMesh, PanelVertex, band::BandFit, surface::RaySurface, tailor::Section,
};

/// Belt pouch dimensions at 1.75 m stature.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PouchPattern {
    /// Angle around the belt in radians. Zero faces front and positive angles go to the wearer's left.
    pub angle: f32,
    /// Width along the strap, in metres.
    pub width_m: f32,
    /// Height of the pouch below its suspension loops.
    pub height_m: f32,
    /// Thickness from the back panel to the flap.
    pub depth_m: f32,
}

impl Default for PouchPattern {
    fn default() -> Self {
        Self {
            angle: -1.08,
            width_m: 0.135,
            height_m: 0.125,
            depth_m: 0.047,
        }
    }
}

impl PouchPattern {
    /// Mount a pouch on the supplied belt, inheriting the nearest strap vertex's skin weights.
    /// An optional skirt supplies clearance for the bottom of the pouch.
    #[allow(clippy::too_many_lines)]
    pub fn build(
        self,
        profile: &BodyProfile<'_>,
        belt: &BakedMesh,
        skirt: Option<&BakedMesh>,
        leather: MaterialBinding,
        hardware: MaterialBinding,
    ) -> Vec<BakedMesh> {
        let scale = profile.height / 1.75;
        let (low, high) = belt
            .positions
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p.y), hi.max(p.y))
            });
        if low > high {
            return Vec::new();
        }
        let y = f32::midpoint(low, high);
        let width = self.width_m.clamp(0.06, 0.23) * scale;
        let height = self.height_m.clamp(0.05, 0.20) * scale;
        let depth = self.depth_m.clamp(0.02, 0.085) * scale;
        let (sin_angle, cos_angle) = self.angle.sin_cos();
        let outward = Vec3::new(sin_angle, 0., cos_angle);
        let along = Vec3::new(cos_angle, 0., -sin_angle);
        let center = Vec3::new(0., y, Section::measure(profile, y).center_z);
        let Some(hit) = RaySurface::from_mesh(belt).radius(center, outward, profile.height) else {
            return Vec::new();
        };
        let anchor = center + outward * (hit + 0.004 * scale);
        let Some((id, _)) = belt.positions.iter().enumerate().min_by(|(_, a), (_, b)| {
            a.distance_squared(anchor)
                .total_cmp(&b.distance_squared(anchor))
        }) else {
            return Vec::new();
        };
        let vertex = |p| PanelVertex {
            p,
            joints: belt.joint_indices[id],
            weights: belt.joint_weights[id],
        };
        let bottom = low - height;
        let flare = skirt
            .and_then(|mesh| BandFit::measure(mesh, bottom, low, 32, 0.007 * scale))
            .map_or(0., |band| {
                (band.enclose(anchor, center.z) - anchor).dot(outward)
            });
        let local = |x: f32, down: f32, z: f32| {
            vertex(
                anchor + along * x * width - Vec3::Y * (y - low + down * height)
                    + outward * (z * depth + flare * down.clamp(0., 1.)),
            )
        };
        let mut shell = PanelMesh::default();
        shell.grid(40, 12, true, |u, v| {
            let (lateral, forward) = (u * TAU).sin_cos();
            let ease = (PI * v).sin();
            let end = (v / 0.13).min((1. - v) / 0.13).min(1.);
            let x = 0.48 * lateral.signum() * lateral.abs().powf(0.68) * (0.86 + 0.14 * end);
            let z = 0.50
                + 0.48 * forward.signum() * forward.abs().powf(0.65) * (0.81 + 0.19 * end)
                + 0.055 * ease;
            local(x, v * (1. - 0.09 * lateral.abs().powi(3)), z)
        });
        // Close the base with a turned seam and fold the flap over the mouth.
        shell.grid(18, 4, false, |u, v| {
            let x = 2. * u - 1.;
            let span = (1. - x.abs().powf(2. / 0.68)).max(0.).powf(0.325);
            local(
                x * 0.48 * 0.86,
                1. - 0.09 * x.abs().powf(3. / 0.68),
                0.50 + (v - 0.5) * 0.96 * 0.81 * span,
            )
        });
        let flap = |u: f32, v: f32| {
            let x = 2. * u - 1.;
            let roll = (v / 0.35).min(1.);
            let hang = ((v - 0.35) / 0.65).max(0.);
            local(
                0.48 * x * (1. - 0.12 * hang),
                0.04 - 0.08 * (PI * roll).sin() + hang * (0.65 - 0.20 * x * x),
                0.11 + 0.97 * roll + 0.04 * (PI * hang).sin() - 0.12 * x * x,
            )
        };
        shell.grid(20, 16, false, flap);
        for x in [-0.28, 0.28] {
            shell.grid(4, 10, false, |u, v| {
                let p = anchor
                    + along * (x + 0.11 * (u - 0.5)) * width
                    + Vec3::Y * ((high - y) * 0.93 - v * (high - low) * 1.6)
                    + outward * (0.007 * scale + 0.04 * depth * (PI * v).sin());
                vertex(p)
            });
        }
        let mut stud = PanelMesh::default();
        let base = flap(0.5, 0.86).p;
        stud.patch(16, 4, false, |u, v| {
            let (a, b) = (TAU * u).sin_cos();
            let r = 0.006 * scale * (v * PI * 0.5).cos();
            (
                vertex(
                    base + (along * a + Vec3::Y * b) * r + outward * (0.002 + 0.003 * v) * scale,
                ),
                Vec2::new(u, 0.25 + 0.5 * v),
            )
        });
        vec![
            shell.finish("belt_pouch".into(), leather),
            stud.finish("pouch_stud".into(), hardware),
        ]
    }
}
