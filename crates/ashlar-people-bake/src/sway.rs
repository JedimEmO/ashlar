//! What of a pack's own body hangs loose, as shapes a runtime can swing.
//!
//! A pack says which of its surfaces hang loose from which bone, and how loose each lies
//! ([`PackSway`]). Here each part of those surfaces gets the sway's shapes, which move it
//! by as much as it is loose, and the sway gets the point its weight rests at: the middle
//! of what it moves, in the bone's own frame.
//!
//! Nothing here knows where the body is under a skirt or behind a head of hair, in a pose
//! nobody has seen yet. What hangs is taken to hang round the upright line through its
//! bone with the body inside it, so a point of it is moved away from that line and round
//! it and never toward it: the side a swing would press into the body stays where the
//! skin put it, and the other side flies out.

use ashlar_people::{
    BakedMesh, FittedBone, Looseness, PackSway, RuntimeMorphTarget,
    cooked::{CookedSway, Way, sway_shape},
};
use glam::Vec3;

/// Under this a surface is held. A part that is nowhere looser gets no shapes.
const HELD: f32 = 1e-3;

/// What hangs this near the upright line through its bone, in metres, is on no side of
/// it, and swings every way. From here to the line the keeping out fades.
const ON_THE_LINE: f32 = 0.03;

/// The shapes of a sway that is loose as `loose` says: the axis of each and its way.
const fn shapes(loose: &Looseness) -> &'static [(usize, Way)] {
    match loose {
        Looseness::Hanging { .. } => &[
            (0, Way::Forth),
            (0, Way::Back),
            (2, Way::Forth),
            (2, Way::Back),
        ],
        Looseness::Round { .. } => &[(0, Way::Both), (1, Way::Both), (2, Way::Both)],
    }
}

/// Where a sway left a metre along `axis`, `way`, takes its loosest point resting at
/// `at`, with its bone resting at `bone`.
fn carried(loose: &Looseness, at: Vec3, bone: Vec3, axis: usize, way: Way) -> Vec3 {
    let along = match way {
        Way::Back => -Vec3::AXES[axis],
        Way::Both | Way::Forth => Vec3::AXES[axis],
    };
    match loose {
        Looseness::Round { .. } => along,
        Looseness::Hanging { .. } => {
            let out = Vec3::new(at.x - bone.x, 0.0, at.z - bone.z);
            let far = out.length();
            if far < 1e-5 {
                return along;
            }
            let out = out / far;
            let kept = (far / ON_THE_LINE).min(1.0);
            along - out * (along.dot(out).min(0.0) * kept)
        }
    }
}

/// The sways of one pack while its parts are cooked.
pub struct Swaying<'a> {
    sways: &'a [PackSway],
    bones: &'a [FittedBone],
    /// For each sway, the sum of the points it moves, each as often as it is loose, and
    /// the sum of how loose they are.
    moved: Vec<(Vec3, f32)>,
}

impl<'a> Swaying<'a> {
    /// The `sways` of a pack whose skeleton is `bones`.
    pub fn new(sways: &'a [PackSway], bones: &'a [FittedBone]) -> Self {
        Self {
            sways,
            bones,
            moved: vec![(Vec3::ZERO, 0.0); sways.len()],
        }
    }

    /// The bone `sway` hangs from, and which of the bones it is.
    fn bone(&self, sway: &PackSway) -> Option<(usize, &'a FittedBone)> {
        self.bones
            .iter()
            .enumerate()
            .find(|(_, bone)| bone.name == sway.bone)
    }

    /// Whether any sway moves surfaces drawn in the pack's material called `material`.
    pub fn moves(&self, material: &str) -> bool {
        self.sways
            .iter()
            .any(|sway| sway.materials.iter().any(|name| name == material))
    }

    /// Gives `mesh`, drawn in the pack's material called `material`, the shapes of each
    /// sway that moves it.
    pub fn shape(&mut self, mesh: &mut BakedMesh, material: &str) {
        for (sway, moved) in self.sways.iter().zip(&mut self.moved) {
            if !sway.materials.iter().any(|name| name == material) {
                continue;
            }
            let Some(bone) = self.bones.iter().find(|bone| bone.name == sway.bone) else {
                continue;
            };
            let loose: Vec<f32> = mesh
                .positions
                .iter()
                .map(|at| sway.loose.at(*at, bone.world_position))
                .collect();
            if loose.iter().all(|loose| *loose < HELD) {
                continue;
            }
            for (at, loose) in mesh.positions.iter().zip(&loose) {
                moved.0 += *at * *loose;
                moved.1 += *loose;
            }
            for &(axis, way) in shapes(&sway.loose) {
                let carried = |(at, loose): (&Vec3, &f32)| {
                    carried(&sway.loose, *at, bone.world_position, axis, way) * *loose
                };
                mesh.morph_targets.push(RuntimeMorphTarget {
                    name: sway_shape(&sway.name, axis, way),
                    position_deltas: mesh.positions.iter().zip(&loose).map(carried).collect(),
                    normal_deltas: vec![Vec3::ZERO; loose.len()],
                });
            }
        }
    }

    /// The sways as a runtime reads them. One that moved nothing is left out.
    pub fn finish(self) -> Vec<CookedSway> {
        self.sways
            .iter()
            .zip(&self.moved)
            .filter(|(_, (_, loose))| *loose > 0.0)
            .filter_map(|(sway, (sum, loose))| {
                let (index, bone) = self.bone(sway)?;
                let rest = bone.world_rotation.inverse() * (*sum / *loose - bone.world_position);
                Some(CookedSway {
                    name: sway.name.clone(),
                    bone: u16::try_from(index).ok()?,
                    rest: rest.to_array(),
                    rate: sway.rate,
                    damping: sway.damping,
                    reach: sway.reach,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use ashlar_people::{MaterialBinding, PbrFallback};
    use glam::{Mat4, Quat, Vec2};

    use super::*;

    fn bone(name: &str, at: Vec3, turned: Quat) -> FittedBone {
        FittedBone {
            name: name.to_owned(),
            parent: None,
            world_position: at,
            world_tail: at + Vec3::Y * 0.1,
            world_rotation: turned,
            local_translation: at,
            local_rotation: turned,
            inverse_bind_matrix: Mat4::from_rotation_translation(turned, at).inverse(),
            role: None,
            twist: None,
        }
    }

    /// A strip that hangs from 1.7 m to 1.2 m.
    fn strip() -> BakedMesh {
        let positions: Vec<Vec3> = (0..=10_u8)
            .map(|step| Vec3::new(0.0, 1.7 - f32::from(step) * 0.05, -0.1))
            .collect();
        BakedMesh {
            name: "strip".to_owned(),
            normals: vec![Vec3::NEG_Z; positions.len()],
            tangents: Vec::new(),
            uvs: vec![Vec2::ZERO; positions.len()],
            indices: Vec::new(),
            joint_indices: Vec::new(),
            joint_weights: Vec::new(),
            morph_targets: Vec::new(),
            material: MaterialBinding::new("hair", PbrFallback::default()),
            colors: Vec::new(),
            positions,
        }
    }

    fn hair() -> PackSway {
        PackSway {
            name: "hair".to_owned(),
            materials: vec!["cards".to_owned()],
            bone: "head".to_owned(),
            loose: Looseness::Hanging {
                top: 0.1,
                drop: 0.3,
            },
            rate: 1.5,
            damping: 0.4,
            reach: 0.05,
        }
    }

    #[test]
    fn a_part_that_hangs_gets_shapes_that_move_its_loose_end_and_hold_its_top() {
        let sways = [hair()];
        // A head bone at 1.5 m, turned a quarter turn about the vertical.
        let turned = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let bones = [bone("head", Vec3::new(0.0, 1.5, 0.0), turned)];
        let mut swaying = Swaying::new(&sways, &bones);
        assert!(swaying.moves("cards") && !swaying.moves("skin"));
        let mut mesh = strip();
        swaying.shape(&mut mesh, "skin");
        assert!(
            mesh.morph_targets.is_empty(),
            "another material's part is left"
        );
        swaying.shape(&mut mesh, "cards");
        let names: Vec<&str> = mesh.morph_targets.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "sway:hair:+x",
                "sway:hair:-x",
                "sway:hair:+z",
                "sway:hair:-z"
            ]
        );
        // The strip hangs behind the head. It swings to either side and further back,
        // and is not pushed forward into the head.
        let ways = [Vec3::X, Vec3::NEG_X, Vec3::ZERO, Vec3::NEG_Z];
        for (shape, along) in mesh.morph_targets.iter().zip(ways) {
            // Held at 1.6 m and above, loosest at 1.3 m and below.
            assert_eq!(shape.position_deltas[0], Vec3::ZERO);
            assert_eq!(shape.position_deltas[2], Vec3::ZERO);
            assert!((shape.position_deltas[5] - along * 0.5).length() < 1e-4);
            assert!((shape.position_deltas[8] - along).length() < 1e-5);
            assert!((shape.position_deltas[10] - along).length() < 1e-5);
            assert_eq!(shape.normal_deltas.len(), mesh.positions.len());
        }

        let cooked = swaying.finish();
        assert_eq!(cooked.len(), 1);
        assert_eq!((cooked[0].bone, cooked[0].name.as_str()), (0, "hair"));
        // The weight rests in the middle of what is loose, below the bone and behind it,
        // told in the bone's own frame.
        let rest = turned * Vec3::from_array(cooked[0].rest) + Vec3::new(0.0, 1.5, 0.0);
        assert!(rest.x.abs() < 1e-4 && (rest.z + 0.1).abs() < 1e-4, "{rest}");
        assert!((1.2..1.4).contains(&rest.y), "{rest}");
    }

    #[test]
    fn what_hangs_goes_out_from_its_bone_and_round_it_and_never_in() {
        let hangs = Looseness::Hanging {
            top: 0.0,
            drop: 0.2,
        };
        let bone = Vec3::new(0.1, 1.0, 0.0);
        // A hem all round the bone, 20 cm out, and every way it can be carried.
        for step in 0..16_u8 {
            let round = f32::from(step) * std::f32::consts::TAU / 16.0;
            let out = Vec3::new(round.cos(), 0.0, round.sin());
            let at = bone + out * 0.2 - Vec3::Y * 0.3;
            for &(axis, way) in shapes(&hangs) {
                let moved = carried(&hangs, at, bone, axis, way);
                assert!(moved.dot(out) > -1e-6, "{moved} goes in at {out}");
                assert!(moved.y.abs() < 1e-6, "it is as long as it is");
                // Round the bone it goes as far as it was carried.
                let along = if way == Way::Back {
                    -Vec3::AXES[axis]
                } else {
                    Vec3::AXES[axis]
                };
                let across = Vec3::Y.cross(out);
                assert!((moved.dot(across) - along.dot(across)).abs() < 1e-6);
            }
        }
        // Right under the bone it is on no side, and goes every way.
        let under = bone - Vec3::Y * 0.3;
        assert_eq!(carried(&hangs, under, bone, 0, Way::Back), Vec3::NEG_X);
        // Soft flesh goes as it is carried.
        let round = Looseness::Round {
            middles: vec![[0.0; 3]],
            radius: 0.1,
        };
        assert_eq!(carried(&round, bone + Vec3::Z, bone, 2, Way::Both), Vec3::Z);
        assert_eq!(shapes(&round).len(), 3);
    }

    #[test]
    fn a_sway_that_moves_nothing_is_not_cooked() {
        let mut high = hair();
        high.loose = Looseness::Hanging {
            top: -1.0,
            drop: 0.1,
        };
        let mut lost = hair();
        lost.name = "lost".to_owned();
        lost.bone = "tail".to_owned();
        let sways = [high, lost];
        let bones = [bone("head", Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY)];
        let mut swaying = Swaying::new(&sways, &bones);
        let mut mesh = strip();
        swaying.shape(&mut mesh, "cards");
        assert!(mesh.morph_targets.is_empty());
        assert_eq!(swaying.finish(), Vec::new());
    }

    #[test]
    fn soft_flesh_is_loosest_at_its_middles_and_held_a_radius_off() {
        let round = Looseness::Round {
            middles: vec![[0.08, -0.05, 0.1], [-0.08, -0.05, 0.1]],
            radius: 0.08,
        };
        let bone = Vec3::new(0.0, 1.3, 0.0);
        assert!((round.at(Vec3::new(0.08, 1.25, 0.1), bone) - 1.0).abs() < 1e-6);
        assert!((round.at(Vec3::new(-0.08, 1.25, 0.1), bone) - 1.0).abs() < 1e-6);
        assert!((round.at(Vec3::new(0.04, 1.25, 0.1), bone) - 0.5).abs() < 1e-5);
        assert_eq!(round.at(Vec3::new(0.0, 1.25, 0.1), bone), 0.0);
        assert_eq!(round.at(Vec3::new(0.08, 1.4, 0.1), bone), 0.0);
    }
}
