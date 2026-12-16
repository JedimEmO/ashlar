//! The normals of a head of hair made elsewhere.
//!
//! A card is a flat strip. Lit by its own normal, a head of them is lit strip by strip:
//! each catches the light at its own angle, and a parting reads as a row of ribbons. The
//! hair the cards make up is one round mass, and that is what the light should see.

use ashlar_people::BakedMesh;
use glam::{Vec3, Vec4};

/// How much of a card's normal is the mass's. At 1 nothing is left of the card's own, and
/// a lock that stands off the head is lit as if it lay flat on it.
const MASS: f32 = 0.8;

/// How much of the hair's height, from its top, is taken for the crown: what lies over
/// the skull, from which the middle of the head is found.
const CROWN: f32 = 0.2;

/// Turns the normals of `mesh`, the cards of a head of hair, towards those of the mass of
/// hair they make up, and its tangents with them.
///
/// The mass is round over the crown, where it faces out from the middle of the head, and
/// below the middle it faces out from the line straight down through the neck, as hair
/// that hangs does. The middle is found from the cards: it lies under the crown's centre,
/// as far below the top as the crown is wide. A card keeps a share of its own normal,
/// turned to the side the mass faces, so locks still catch the light apart.
pub fn lit_as_a_mass(mesh: &mut BakedMesh) {
    let Some(middle) = middle_of_the_head(&mesh.positions) else {
        return;
    };
    for (at, normal) in mesh.positions.iter().zip(&mut mesh.normals) {
        let from = Vec3::new(middle.x, at.y.min(middle.y), middle.z);
        let Some(out) = (*at - from).try_normalize() else {
            continue;
        };
        let own = if normal.dot(out) < 0.0 {
            -*normal
        } else {
            *normal
        };
        *normal = (out * MASS + own * (1.0 - MASS)).normalize_or(out);
    }
    for (tangent, normal) in mesh.tangents.iter_mut().zip(&mesh.normals) {
        let across = tangent.truncate();
        if let Some(across) = (across - *normal * across.dot(*normal)).try_normalize() {
            *tangent = Vec4::new(across.x, across.y, across.z, tangent.w);
        }
    }
}

/// The middle of the head that hair at `positions` grows on, `None` for no hair.
pub(crate) fn middle_of_the_head(positions: &[Vec3]) -> Option<Vec3> {
    let (low, high) = bounds(positions.iter().copied())?;
    let crown_from = high.y - (high.y - low.y) * CROWN;
    let (crown_low, crown_high) =
        bounds(positions.iter().copied().filter(|at| at.y >= crown_from))?;
    let across = crown_high - crown_low;
    let radius = (across.x + across.z) * 0.25;
    let centre = (crown_low + crown_high) * 0.5;
    Some(Vec3::new(centre.x, high.y - radius, centre.z))
}

/// The corners of the box round `points`.
fn bounds(points: impl Iterator<Item = Vec3>) -> Option<(Vec3, Vec3)> {
    points.fold(None, |held, at| {
        Some(held.map_or((at, at), |(low, high): (Vec3, Vec3)| {
            (low.min(at), high.max(at))
        }))
    })
}

#[cfg(test)]
mod tests {
    use ashlar_people::MaterialBinding;
    use glam::Vec2;

    use super::*;

    /// Strips hanging from the crown of a head 0.1 m in radius, round it, each a flat card
    /// facing wherever `facing` turns it from the way out.
    fn head_of_cards(facing: f32) -> BakedMesh {
        let mut mesh = BakedMesh {
            name: "cards".to_owned(),
            positions: Vec::new(),
            normals: Vec::new(),
            tangents: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            joint_indices: Vec::new(),
            joint_weights: Vec::new(),
            morph_targets: Vec::new(),
            material: MaterialBinding::new("hair", ashlar_people::PbrFallback::default()),
            colors: Vec::new(),
        };
        let top = 1.7;
        for card in 0..24_u8 {
            let bearing = f32::from(card) / 24.0 * std::f32::consts::TAU;
            let out = Vec3::new(bearing.cos(), 0.0, bearing.sin());
            let turned = bearing + facing;
            let normal = Vec3::new(turned.cos(), 0.0, turned.sin());
            let across = normal.cross(Vec3::Y);
            for step in 0..=10_u8 {
                let down = f32::from(step) * 0.05;
                // Over the skull the card follows it; below, it hangs.
                let (reach, height) = if down < 0.1 {
                    let angle = (1.0 - down / 0.1).acos();
                    (0.1 * angle.sin(), top - 0.1 + 0.1 * angle.cos())
                } else {
                    (0.1, top - down)
                };
                for side in [-0.01, 0.01] {
                    mesh.positions
                        .push(out * reach + Vec3::Y * height + across * side);
                    mesh.normals.push(normal);
                    mesh.tangents.push(across.extend(1.0));
                    mesh.uvs.push(Vec2::ZERO);
                }
            }
        }
        mesh
    }

    #[test]
    fn the_middle_of_a_head_is_found_from_the_hair_on_it() {
        let middle = middle_of_the_head(&head_of_cards(0.0).positions).expect("hair");
        assert!(middle.x.abs() < 0.005 && middle.z.abs() < 0.005, "{middle}");
        assert!(
            (middle.y - 1.6).abs() < 0.02,
            "under the crown by the head's radius: {middle}"
        );
        assert_eq!(middle_of_the_head(&[]), None);
    }

    #[test]
    fn cards_turned_any_way_are_lit_as_the_mass_they_make_up() {
        // Edge on to the way out, and facing in: lit by their own normals, the first
        // would be lit from the side and the second from behind.
        for facing in [std::f32::consts::FRAC_PI_2, std::f32::consts::PI] {
            let mut mesh = head_of_cards(facing);
            lit_as_a_mass(&mut mesh);
            for ((at, normal), tangent) in
                mesh.positions.iter().zip(&mesh.normals).zip(&mesh.tangents)
            {
                assert!((normal.length() - 1.0).abs() < 1e-4);
                let out = if at.y < 1.6 {
                    Vec3::new(at.x, 0.0, at.z).normalize()
                } else {
                    (*at - Vec3::new(0.0, 1.6, 0.0)).normalize()
                };
                assert!(
                    normal.dot(out) > 0.9,
                    "at {at} the card faces {normal}, and the mass {out}"
                );
                assert!(
                    tangent.truncate().dot(*normal).abs() < 1e-3,
                    "the tangent lies in the surface"
                );
                assert!((tangent.truncate().length() - 1.0).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn hanging_hair_faces_out_and_not_down() {
        let mut mesh = head_of_cards(0.3);
        lit_as_a_mass(&mut mesh);
        let low = mesh
            .positions
            .iter()
            .zip(&mesh.normals)
            .filter(|(at, _)| at.y < 1.35)
            .map(|(_, normal)| normal.y.abs())
            .fold(0.0, f32::max);
        assert!(low < 0.05, "hair below the head leans {low} up or down");
    }
}
