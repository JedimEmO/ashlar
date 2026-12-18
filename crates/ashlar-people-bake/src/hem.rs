//! Leg-driven folds for tunics and full skirts. The skinning pass comes after
//! the morphs, so each target must undo the blended turn of the cloth first.
mod drape;
use ashlar_people::{
    FittedSkeleton, compute_smooth_normals,
    cooked::{CookedMesh, CookedMorph},
};
use ashlar_people_anim::{HemLift, Rig, Side};
use glam::{Mat3, Vec3};

fn ramp(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

const LONG: f32 = 0.375;

struct Panel {
    waist: f32,
    scale: f32,
    hips: [Vec3; 2],
    pelvis: u16,
    thighs: [u16; 2],
    spine: u16,
}

impl Panel {
    fn of(rig: &Rig, mesh: &CookedMesh) -> Option<Self> {
        let root = |side| rig.leg(side).upper;
        let hips = Side::BOTH.map(|s| rig.bind(root(s)));
        // Hip spacing changes independently of stature and thigh depth.
        // Size the lap in the same frame as the seated hands.
        let thigh = |side| rig.bind(root(side)).distance(rig.bind(rig.leg(side).lower));
        let scale = f32::midpoint(thigh(Side::Left), thigh(Side::Right)) / 0.434;
        let waist = mesh
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f32::NEG_INFINITY, f32::max);
        let hem = mesh
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f32::INFINITY, f32::min);
        // A floor-length dress needs a different cut around the knees.
        if !(0.55..1.65).contains(&scale) || !(0.155..LONG).contains(&((waist - hem) / scale)) {
            return None;
        }
        Some(Self {
            waist,
            scale,
            hips,
            pelvis: u16::try_from(rig.pelvis).ok()?,
            thighs: [
                u16::try_from(root(Side::Left)).ok()?,
                u16::try_from(root(Side::Right)).ok()?,
            ],
            spine: u16::try_from(*rig.spine.first()?).ok()?,
        })
    }

    // Sew both sides of the front opening to the same weights. The belt
    // line retains its original seam. The thighs share the centre folds.
    fn rig(&self, mesh: &mut CookedMesh) {
        for (i, &xyz) in mesh.positions.iter().enumerate() {
            let p = Vec3::from(xyz);
            let fall = (self.waist - p.y) / self.scale;
            if fall < 0.002 {
                continue;
            }
            let left = ramp((p.x / self.scale + 0.092) / 0.184);
            let flex = ramp((fall - 0.007) / 0.201);
            let spine = 0.35 * (1. - ramp(fall / 0.065));
            mesh.joint_indices[i] = [self.pelvis, self.thighs[0], self.thighs[1], self.spine];
            mesh.joint_weights[i] = [
                (1. - flex) * (1. - spine),
                flex * left,
                flex * (1. - left),
                spine * (1. - flex),
            ];
        }
    }

    fn knee(&self, mesh: &CookedMesh, side: Side, degrees: f32) -> Vec<[f32; 3]> {
        let angle = degrees.to_radians();
        let turn = Mat3::from_rotation_x(-angle);
        let hip = self.hips[usize::from(matches!(side, Side::Right))];
        let half = (2. * angle).sin();
        let scale = self.scale;
        mesh.positions
            .iter()
            .enumerate()
            .map(|(i, &xyz)| {
                let p = Vec3::from(xyz);
                let drop = self.waist - p.y;
                if drop < 0.002 * scale {
                    return [0.; 3];
                }
                let forward = (p.z - hip.z) / scale;
                let across = p.x * side.sign() / scale;
                let mask = ramp((forward + 0.048) / 0.103) * ramp((across + 0.071) / 0.142);
                let [_, left, right, _] = mesh.joint_weights[i];
                let linear = Mat3::IDENTITY * (1. - left - right) + turn * (left + right);
                let offset = self.hips[0] * left + self.hips[1] * right;
                let bent = linear * p + offset - turn * offset;
                // Round the lap towards the side seam. Leave extra space for
                // the knee halfway up, before the cloth settles on both legs.
                let edge = ramp((across - 0.11) / 0.114);
                let hip_line = (0.119 - 0.012 * ramp(drop / (0.17 * scale)) - 0.026 * edge) * scale;
                let rise = ramp(drop / (0.082 * scale))
                    * ((hip.y + hip_line - self.waist) * angle.sin().powi(2)
                        + 0.022 * scale * half);
                let run = drop * angle.sin() * (0.51 - 0.12 * edge + 0.24 * half);
                let goal = Vec3::new(p.x, self.waist - drop * angle.cos() + rise, p.z + run);
                (linear.inverse() * (goal - bent) * mask).to_array()
            })
            .collect()
    }

    fn stride(&self, mesh: &CookedMesh) -> Vec<[f32; 3]> {
        mesh.positions
            .iter()
            .map(|&p| {
                let drop = (self.waist - p[1]) / self.scale;
                let centre = ramp(1. - p[0].abs() / (0.114 * self.scale));
                let amount =
                    ramp((p[2] / self.scale - 0.044) / 0.072) * centre * ramp(drop / 0.139);
                [
                    0.,
                    -0.006 * self.scale * amount,
                    0.081 * self.scale * amount,
                ]
            })
            .collect()
    }
}

pub(super) fn fit(mesh: &mut CookedMesh, skeleton: &FittedSkeleton, closed: bool) {
    if !mesh.morphs.is_empty()
        || mesh.joint_weights.len() != mesh.positions.len()
        || mesh.joint_indices.len() != mesh.positions.len()
        || mesh.normals.len() != mesh.positions.len()
    {
        return;
    }
    let Some(rig) = Rig::new(skeleton) else {
        return;
    };
    let Some(panel) = Panel::of(&rig, mesh) else {
        if closed {
            drape::fit(mesh, &rig);
        }
        return;
    };
    panel.rig(mesh);
    let offsets = [
        panel.knee(mesh, Side::Left, 45.),
        panel.knee(mesh, Side::Right, 45.),
        panel.knee(mesh, Side::Left, 90.),
        panel.knee(mesh, Side::Right, 90.),
        panel.stride(mesh),
    ];
    for (name, positions) in HemLift::NAMES.into_iter().zip(offsets) {
        let moved: Vec<_> = mesh
            .positions
            .iter()
            .zip(&positions)
            .map(|(&p, &d)| Vec3::from(p) + Vec3::from(d))
            .collect();
        let normals = compute_smooth_normals(&moved, &mesh.indices)
            .into_iter()
            .zip(&mesh.normals)
            .map(|(n, &rest)| (n - Vec3::from(rest)).to_array())
            .collect();
        mesh.morphs.push(CookedMorph {
            name: name.into(),
            positions,
            normals,
        });
    }
}
