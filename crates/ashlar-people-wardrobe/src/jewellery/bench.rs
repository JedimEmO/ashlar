//! Goldsmith'sin tools. Local coordinates in millimetres, +Y up, +Z out.
use crate::{PanelMesh, PanelVertex};
use ashlar_people::{BakedMesh, MaterialBinding};
use glam::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

pub(super) struct Bench {
    pub frame: Quat,
    pub pin: PanelVertex,
    pub scale: f32,
    pub mesh: PanelMesh,
}

impl Bench {
    /// Make a patch in the tangent plane of the clasp. Every vertex
    /// takes the weighting of the attachment, including the fastener.
    fn patch(&mut self, around: usize, along: usize, mut surface: impl FnMut(f32, f32) -> Vec3) {
        self.mesh.grid(around, along, false, |u, v| PanelVertex {
            p: self.pin.p + self.frame * (surface(u, v) * (self.scale * 0.001)),
            ..self.pin
        });
    }

    /// Rounded leaf or grain centred on the local Y axis.
    pub fn bead(&mut self, centre: Vec3, radius: Vec3, angle: f32) {
        let turn = Quat::from_rotation_z(angle);
        self.patch(9, 7, |u, v| {
            let (sin, cos) = (u * TAU).sin_cos();
            let (y, lat) = ((v - 0.5) * PI).sin_cos();
            centre + turn * (radius * Vec3::new(cos * lat, y, -sin * lat))
        });
    }

    pub fn wire(&mut self, a: Vec3, b: Vec3, radius: f32) {
        let Some(axis) = (b - a).try_normalize() else {
            return;
        };
        let orientation = Quat::from_rotation_arc(Vec3::Y, axis);
        self.patch(8, 1, |u, v| {
            let (sin, cos) = (u * TAU).sin_cos();
            a.lerp(b, v) + orientation * (radius * Vec3::new(cos, 0., -sin))
        });
    }

    /// Elliptical setting with a round wire section.
    pub fn bezel(&mut self, centre: Vec3, rx: f32, ry: f32, radius: f32) {
        self.patch(32, 8, |u, v| {
            let (sin, cos) = (u * TAU).sin_cos();
            let (z, dr) = (v * TAU).sin_cos();
            centre
                + Vec3::new(
                    (rx + radius * dr) * cos,
                    (ry + radius * dr) * sin,
                    radius * z,
                )
        });
    }

    /// One small oval link. Use fewer sides than on the large setting.
    pub fn link(&mut self, half_length: f32) {
        self.patch(12, 5, |u, v| {
            let (sin, cos) = (u * TAU).sin_cos();
            let (rise, spread) = (v * TAU).sin_cos();
            Vec3::new(
                (half_length + 0.68 * spread) * cos,
                (1.94 + 0.68 * spread) * sin,
                0.68 * rise,
            )
        });
    }

    pub fn finish(self, name: &str, material: MaterialBinding) -> BakedMesh {
        self.mesh.finish_sewn(name.into(), material)
    }
}
