//! A work harness of webbing straps over a suit: a strap up each side of the chest, over
//! the shoulder and down the back to the belt, a strap across the chest with a buckle, and
//! one across the shoulder blades.
//!
//! Each strap is laid on the garment it is worn over. A ray is cast out from inside the
//! body along the strap's path, the strap is put where it meets the garment and a little
//! off it, and each of its points takes the skin weights of the garment under it, so it
//! moves with the cloth.

use std::f32::consts::PI;

use ashlar_people::BakedMesh;
use glam::{FloatExt, Vec3};

use crate::pattern::FittingSkin;
use crate::surface::RaySurface;
use crate::wardrobe::{EquipmentBuildContext, EquipmentPartBuilder, FittingSurfaces};
use crate::{PanelMesh, PanelVertex, TailoredOutput, tailor::make_material_binding};

/// Half the width of a strap, metres at 1.75 m.
const STRAP: f32 = 0.019;
/// How far a strap stands off the garment under it.
const STAND_OFF: f32 = 0.004;
/// How far each strap runs from the middle of the chest, as a share of the shoulder joint's.
const SPREAD: f32 = 0.56;

/// The harness, worn over a suit and under a belt.
pub(crate) struct HarnessBuilder;

impl EquipmentPartBuilder for HarnessBuilder {
    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
        // Laid on the body when there is nothing worn under it.
        build_harness(ctx, None)
    }

    fn build_fitted(
        &self,
        ctx: &EquipmentBuildContext<'_>,
        surfaces: &FittingSurfaces<'_>,
    ) -> TailoredOutput {
        build_harness(ctx, surfaces.get("waist"))
    }

    fn layer_thickness_m(&self) -> f32 {
        0.006
    }
}

/// What a strap is laid on: the garment's surface for rays and for skin weights.
struct Bed<'a> {
    rays: RaySurface,
    skin: FittingSkin<'a>,
}

impl Bed<'_> {
    /// Where a ray from `origin` along `dir` meets the bed, stood off it, with the bed's
    /// skin weights.
    fn meet(&self, origin: Vec3, dir: Vec3, scale: f32) -> Option<PanelVertex> {
        let depth = self.rays.radius(origin, dir, 0.45 * scale)?;
        let mut pt = PanelVertex::rigid(origin + dir * depth, 0);
        self.skin.fit(&mut pt, STAND_OFF * scale, 1.0);
        Some(pt)
    }
}

fn build_harness(ctx: &EquipmentBuildContext<'_>, worn_over: Option<&BakedMesh>) -> TailoredOutput {
    let w = ctx.wardrobe;
    let profile = ctx.profile;
    let webbing = make_material_binding("cloth:webbing", w.secondary_dye, None, 0., 0.78, w.wear);
    let buckle = make_material_binding("polymer:rubber", w.leather_tint, None, 0., 0.55, w.wear);
    let bed = match worn_over {
        Some(mesh) => Bed {
            rays: RaySurface::from_mesh(mesh),
            skin: FittingSkin::garment(mesh),
        },
        None => Bed {
            rays: RaySurface::new(profile, ashlar_people::BodyRegionMask::TORSO),
            skin: FittingSkin::body(profile, ashlar_people::BodyRegionMask::TORSO),
        },
    };
    let scale = profile.height / 1.75;
    let shoulder = profile.bone_pos(&["upperarm_l"], Vec3::new(0.12, 0.80, 0.0));
    let waist = profile.waist_y();
    let low = waist + 0.035 * scale;
    let turn = shoulder.y - 0.13 * scale;
    let centre_z = |y: f32| {
        let front = profile.torso_point(y, 0.0, 0.0).0.z;
        let back = profile.torso_point(y, PI, 0.0).0.z;
        f32::midpoint(front, back)
    };

    let mut straps = PanelMesh::default();
    let mut hardware = PanelMesh::default();
    for side in [-1.0_f32, 1.0] {
        let x = side * SPREAD * shoulder.x.abs();
        // Up the front, over the shoulder, and down the back: a ray out from inside the body
        // at each step along it.
        let ray = |t: f32| -> (Vec3, Vec3) {
            if t < 1.0 {
                let y = low.lerp(turn, t);
                (Vec3::new(x, y, centre_z(y)), Vec3::Z)
            } else if t < 2.0 {
                let angle = (t - 1.0) * PI;
                (
                    Vec3::new(x, turn, centre_z(turn)),
                    Vec3::new(0.0, angle.sin(), angle.cos()),
                )
            } else {
                let y = turn.lerp(low, t - 2.0);
                (Vec3::new(x, y, centre_z(y)), Vec3::NEG_Z)
            }
        };
        lay_strap(&mut straps, &bed, scale, 48, |k| ray(3.0 * k), side > 0.0);
    }
    // Across the chest, and across the back between the shoulder blades.
    for (dir, y) in [
        (Vec3::Z, turn - 0.05 * scale),
        (Vec3::NEG_Z, turn - 0.02 * scale),
    ] {
        let reach = SPREAD * shoulder.x.abs() + STRAP * scale;
        let ray = |k: f32| {
            let x = (-reach).lerp(reach, k);
            (Vec3::new(x, y, centre_z(y)), dir)
        };
        lay_strap(&mut straps, &bed, scale, 12, ray, dir.z < 0.0);
        if dir.z > 0.0
            && let Some(at) = bed.meet(Vec3::new(0.0, y, centre_z(y)), dir, scale)
        {
            buckle_box(&mut hardware, at, scale);
        }
    }
    TailoredOutput {
        meshes: vec![
            straps.finish("work_harness".into(), webbing),
            hardware.finish("work_harness_buckle".into(), buckle),
        ],
        cloth: Vec::new(),
    }
}

/// A strap along the rays `ray` gives for `0..=1`, in `steps`, laid on `bed`.
fn lay_strap(
    panels: &mut PanelMesh,
    bed: &Bed<'_>,
    scale: f32,
    steps: usize,
    ray: impl Fn(f32) -> (Vec3, Vec3),
    flip: bool,
) {
    let centre: Vec<Option<PanelVertex>> = (0..=steps)
        .map(|k| {
            let (origin, dir) = ray(k as f32 / steps as f32);
            bed.meet(origin, dir, scale)
        })
        .collect();
    let centre: Vec<PanelVertex> = centre.into_iter().flatten().collect();
    if centre.len() < 2 {
        return;
    }
    let mut rows = Vec::with_capacity(centre.len());
    for (k, pt) in centre.iter().enumerate() {
        let ahead = centre[(k + 1).min(centre.len() - 1)].p;
        let behind = centre[k.saturating_sub(1)].p;
        let along = (ahead - behind).normalize_or(Vec3::Y);
        // Outward is away from the body's middle, square to the strap.
        let out = (pt.p - Vec3::new(0.0, pt.p.y, 0.0)).normalize_or(Vec3::Z);
        let out = (out - along * out.dot(along)).normalize_or(Vec3::Z);
        let across = along.cross(out).normalize_or(Vec3::X);
        let edge = |sign: f32| {
            let mut edge = *pt;
            edge.p += across * sign * STRAP * scale;
            bed.skin.fit(&mut edge, STAND_OFF * scale, 1.0);
            edge
        };
        rows.push([edge(-1.0), edge(1.0)]);
    }
    let rows_len = rows.len() - 1;
    panels.grid(1, rows_len, flip, |u, v| {
        let k = ((v * rows_len as f32).round() as usize).min(rows_len);
        rows[k][usize::from(u > 0.5)]
    });
}

/// A buckle: a flat box at `at`, square to the chest.
fn buckle_box(panels: &mut PanelMesh, at: PanelVertex, scale: f32) {
    let [w, h, d] = [0.030 * scale, 0.026 * scale, 0.008 * scale];
    let corner = |x: f32, y: f32, z: f32| PanelVertex {
        p: at.p + Vec3::new(x * w, y * h, z * d),
        ..at
    };
    // Front, then the four sides.
    let faces: [[[f32; 3]; 4]; 5] = [
        [[-1., -1., 1.], [1., -1., 1.], [1., 1., 1.], [-1., 1., 1.]],
        [[-1., 1., 0.], [-1., 1., 1.], [1., 1., 1.], [1., 1., 0.]],
        [[-1., -1., 0.], [1., -1., 0.], [1., -1., 1.], [-1., -1., 1.]],
        [[1., -1., 0.], [1., 1., 0.], [1., 1., 1.], [1., -1., 1.]],
        [[-1., -1., 0.], [-1., -1., 1.], [-1., 1., 1.], [-1., 1., 0.]],
    ];
    for face in faces {
        let ids = face.map(|[x, y, z]| {
            panels.vertex(
                corner(x * 0.5, y * 0.5, z),
                glam::Vec2::new(0.5 + x * 0.25, 0.5 + y * 0.25),
            )
        });
        panels.quad(ids, false);
    }
}
