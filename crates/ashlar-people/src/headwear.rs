//! The fitted opening shared by a brimmed hat and the groom beneath it.

use glam::{Vec2, Vec3};

use crate::{BodyRegion, CanonicalMesh};

/// Elliptical hat opening in the character's bind space.
#[derive(Clone, Copy, Debug)]
pub struct HatOpening {
    /// Centre of the lower crown.
    pub center: Vec3,
    /// Inside radii along X and Z in metres.
    pub radii: Vec2,
    scale: f32,
}

impl HatOpening {
    /// Measure the scalp after identity morphs and height scaling.
    pub fn measure(mesh: &CanonicalMesh, positions: &[Vec3]) -> Option<Self> {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        let mut foot = f32::INFINITY;
        let mut top = f32::NEG_INFINITY;
        for (quad, region) in mesh.quads.iter().zip(&mesh.face_regions) {
            for &i in quad {
                let p = *positions.get(i as usize)?;
                foot = foot.min(p.y);
                top = top.max(p.y);
                if *region == BodyRegion::Scalp {
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
            }
        }
        if !hi.is_finite() {
            return None;
        }
        let scale = (top - foot).max(0.1) / 1.75;
        let center = Vec3::new(
            lo.x.midpoint(hi.x),
            hi.y - 0.075 * scale,
            lo.z.midpoint(hi.z),
        );
        let radii = Vec2::new((hi.x - lo.x) * 0.5, (hi.z - lo.z) * 0.5)
            .max(Vec2::new(0.073, 0.096) * scale)
            + Vec2::splat(0.013 * scale);
        Some(Self {
            center,
            radii,
            scale,
        })
    }

    /// Guide exposed locks into the opening and compress the hidden roots inside the crown.
    pub fn tuck(&self, p: Vec3) -> Vec3 {
        let mut d = p - self.center;
        let blend = ((d.y / self.scale + 0.075) / 0.060).clamp(0., 1.);
        if blend == 0. {
            return p;
        }
        let radial = (Vec2::new(d.x, d.z) / self.radii).length();
        let inset = (0.94 / radial.max(0.94)).min(1.);
        let factor = 1. + (inset - 1.) * blend * blend * (3. - 2. * blend);
        d.x *= factor;
        d.z *= factor;
        if d.y > 0. {
            // Smoothly flatten the roots within the lowest 8 mm of the crown.
            let limit = 0.008 * self.scale;
            d.y = limit * d.y / (limit + d.y);
        }
        self.center + d
    }
}
