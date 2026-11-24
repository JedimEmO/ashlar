//! Locate lash roots at the boundary between the eyeball and the deformed eyelid.

use ashlar_people::{BakedMesh, EyeAnchor, RuntimeMorphTarget};
use glam::{Vec2, Vec3};

struct Contact {
    point: Vec3,
    triangle: [usize; 3],
    weights: Vec3,
}

fn skin_at(screen: Vec2, skin: &BakedMesh, triangles: &[[usize; 3]]) -> Option<Contact> {
    triangles
        .iter()
        .filter_map(|&triangle| {
            let [origin, b, c] = triangle.map(|i| skin.positions[i]);
            let ab = (b - origin).truncate();
            let ac = (c - origin).truncate();
            let offset = screen - origin.truncate();
            let det = ab.perp_dot(ac);
            if det.abs() < 1e-12 {
                return None;
            }
            let u = offset.perp_dot(ac) / det;
            let v = ab.perp_dot(offset) / det;
            if u.min(v) < 0. || u + v > 1. {
                return None;
            }
            let weights = Vec3::new(1. - u - v, u, v);
            Some(Contact {
                point: origin * weights.x + b * u + c * v,
                triangle,
                weights,
            })
        })
        .max_by(|a, b| a.point.z.total_cmp(&b.point.z))
}

fn lid_contact(
    eye: EyeAnchor,
    x: f32,
    upper: bool,
    skin: &BakedMesh,
    nearby: &[[usize; 3]],
) -> Option<Contact> {
    let r = eye.radius;
    let sign = if upper { 1. } else { -1. };
    // Start on the opposite side of the pupil to include lids that cross its centre.
    let coord = |t: f32| Vec2::new(x, eye.center.y + sign * r * t);
    let covering = |t| {
        let p = coord(t);
        let z = (r * r - p.distance_squared(eye.center.truncate()))
            .max(0.)
            .sqrt();
        skin_at(p, skin, nearby).filter(|h| h.point.z >= eye.center.z + z - r * 0.02)
    };
    let mut visible = false;
    let mut last = -0.38;
    for i in 0..=32 {
        let t = -0.38 + 0.040 * i as f32;
        if covering(t).is_some() {
            if visible {
                let mut inside = last;
                let mut outside = t;
                for _ in 0..5 {
                    let mid = f32::midpoint(inside, outside);
                    if covering(mid).is_some() {
                        outside = mid;
                    } else {
                        inside = mid;
                    }
                }
                return covering(outside);
            }
        } else {
            visible = true;
        }
        last = t;
    }
    None
}

pub(super) struct EyelidSurface<'a> {
    eye: EyeAnchor,
    skin: &'a BakedMesh,
    nearby: Vec<[usize; 3]>,
    blink: Option<&'a RuntimeMorphTarget>,
}

impl<'a> EyelidSurface<'a> {
    pub(super) fn new(eye: EyeAnchor, skin: &'a BakedMesh) -> Self {
        let nearby: Vec<_> = skin
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|tri| tri.map(|i| i as usize))
            .filter(|tri| {
                let points = tri.map(|i| skin.positions[i] - eye.center);
                let lo = points[0].min(points[1]).min(points[2]);
                let hi = points[0].max(points[1]).max(points[2]);
                let r = eye.radius;
                lo.x <= r && hi.x >= -r && lo.y <= r && hi.y >= -r && hi.z >= 0. && lo.z <= 1.8 * r
            })
            .collect();
        let morph_name = if eye.center.x >= 0. {
            "eyeBlinkLeft"
        } else {
            "eyeBlinkRight"
        };
        let blink = skin.morph_targets.iter().find(|m| m.name == morph_name);
        Self {
            eye,
            skin,
            nearby,
            blink,
        }
    }

    pub(super) fn fit(&self, root: Vec3, upper: bool, fallback_delta: Vec3) -> (Vec3, Vec3) {
        if let Some(hit) = lid_contact(self.eye, root.x, upper, self.skin, &self.nearby) {
            let fitted = hit.point + Vec3::Z * (self.eye.radius * 0.018);
            if fitted.distance(root) <= self.eye.radius * 0.8 {
                let delta = self.blink.map_or(fallback_delta, |m| {
                    let [a, b, c] = hit.triangle.map(|i| m.position_deltas[i]);
                    a * hit.weights.x + b * hit.weights.y + c * hit.weights.z
                });
                return (fitted, delta);
            }
        }
        (root, fallback_delta)
    }
}
