//! Open leather sandals measured from the foot.

use ashlar_people::{BodyRegion, MaterialBinding};
use glam::{FloatExt, Vec3};

use crate::{BodyProfile, PanelMesh, PanelVertex, TailoredOutput, surface::RaySurface};

/// Fit a slim sole, a diagonal forefoot strap and an instep strap to each foot.
pub fn build_sandals(profile: &BodyProfile<'_>, leather: MaterialBinding) -> TailoredOutput {
    let size = profile.height / 1.75;
    let skin = RaySurface::new(
        profile,
        BodyRegion::Feet
            .bit()
            .with(BodyRegion::ShinL)
            .with(BodyRegion::ShinR),
    );
    let mut sole = PanelMesh::default();
    let mut straps = PanelMesh::default();
    for side in [-1., 1.] {
        let foot = profile.bone(if side > 0. { &["foot_l"] } else { &["foot_r"] });
        let mut edges = Vec::new();
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for (quad, region) in profile
            .canonical
            .quads
            .iter()
            .zip(&profile.canonical.face_regions)
        {
            if *region != BodyRegion::Feet {
                continue;
            }
            let pts = quad.map(|id| profile.deformed[id as usize]);
            if pts[0].x * side <= 0. {
                continue;
            }
            for (&a, &b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
                lo = lo.min(a.z);
                hi = hi.max(a.z);
                edges.push((a, b));
            }
        }
        if hi <= lo {
            continue;
        }
        let ground = profile.min_y;
        let outline = sole_outline(
            &edges,
            lo,
            hi,
            ground,
            size,
            profile.skeleton.bones[foot as usize].world_position.x,
        );
        let point = |t: f32, u: f32, h: f32| {
            let row = t.clamp(0., 1.) * 24.;
            let a = (row as usize).min(23);
            let blend = row - a as f32;
            let x0 = outline[a].0.lerp(outline[a + 1].0, blend);
            let x1 = outline[a].1.lerp(outline[a + 1].1, blend);
            let z = (lo - 0.004 * size).lerp(hi + 0.005 * size, t);
            PanelVertex::rigid(Vec3::new(x0.lerp(x1, u), ground + h * size, z), foot)
        };
        for (h, flip) in [(0.008, false), (0.0005, true)] {
            sole.grid(24, 2, flip, |t, u| point(t, u, h));
        }
        for u in [0., 1.] {
            sole.grid(24, 1, u > 0.5, |t, v| point(t, u, 0.0005 + 0.0075 * v));
        }
        for t in [0., 1.] {
            sole.grid(2, 1, t < 0.5, |u, v| point(t, u, 0.0005 + 0.0075 * v));
        }
        for (base, diagonal) in [(0.72, 0.10), (0.43, -0.14)] {
            straps.grid(18, 3, true, |u, v| {
                let t = base + diagonal * (u - 0.5) * side + (v - 0.5) * 0.066;
                let angle = std::f32::consts::PI * u;
                let mut pt = point(t, 0.5 - 0.5 * angle.cos(), 0.007);
                let center = point(t, 0.5, 0.007).p;
                let radial = Vec3::new(-angle.cos(), angle.sin(), 0.);
                if let Some(distance) = skin.radius(center, radial, 0.15 * size) {
                    pt.p = center + radial * (distance + 0.0035 * size);
                } else {
                    pt.p.y += 0.052 * size * angle.sin();
                }
                pt
            });
        }
    }
    if sole.points.is_empty() {
        return TailoredOutput::default();
    }
    TailoredOutput {
        meshes: vec![
            sole.finish("sandal_soles".into(), leather.clone()),
            straps.finish("sandal_straps".into(), leather),
        ],
        cloth: vec![],
    }
}

fn sole_outline(
    edges: &[(Vec3, Vec3)],
    lo: f32,
    hi: f32,
    ground: f32,
    size: f32,
    ankle_x: f32,
) -> [(f32, f32); 25] {
    // Sample the outline once. The small overhang rounds off the individual toes.
    std::array::from_fn(|i| {
        let t = i as f32 / 24.;
        let z = lo.lerp(hi, 0.012 + 0.976 * t);
        let mut xmin = f32::INFINITY;
        let mut xmax = f32::NEG_INFINITY;
        for &(a, b) in edges {
            if (a.z <= z && b.z > z) || (b.z <= z && a.z > z) {
                let p = a.lerp(b, (z - a.z) / (b.z - a.z));
                if p.y < ground + 0.11 * size {
                    xmin = xmin.min(p.x);
                    xmax = xmax.max(p.x);
                }
            }
        }
        if !xmin.is_finite() {
            let x = ankle_x;
            return (x - 0.018 * size, x + 0.018 * size);
        }
        (xmin - 0.004 * size, xmax + 0.004 * size)
    })
}
