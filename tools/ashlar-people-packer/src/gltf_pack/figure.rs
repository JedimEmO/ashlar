//! Soft tissue in the neutral bind. The nine fields become ordinary signed
//! identity morphs. Growth about bones, skinning and the tailor then see the
//! same person, with no knowledge of the source model or these measures.

use anyhow::{Result, ensure};
use ashlar_people::{
    BodyPack, BodyRegionMask, MorphCategory, MorphTargetDef, SliderDef, SliderRule,
};
use glam::{Vec3, vec3};
use serde::{Deserialize, Serialize};

/// Measurements in metres after import. Y is up and Z is forward. Except
/// for the waist, give the landmark on the positive X side of the body.
/// Reflect it through the waist centre to get the other side.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FigureFrame {
    /// High point on the chest surface.
    pub chest: [f32; 3],
    /// Centre of the trunk at its narrowest point.
    pub waist: [f32; 3],
    /// Furthest point back at the seat.
    pub seat: [f32; 3],
    /// Centre of an upper leg at the fullest part of the thigh.
    pub thigh: [f32; 3],
    /// Centre of a lower leg at the fullest part of the calf.
    pub calf: [f32; 3],
}

const FIELDS: [&str; 9] = [
    "bust_volume",
    "bust_lift",
    "bust_spacing",
    "bust_firmness",
    "waist",
    "abdomen",
    "seat",
    "thigh",
    "calf",
];

// Compact, with a zero derivative at centre and edge. In particular, a
// change in the girth of either leg dies away before the knee and ankle.
fn falloff(x: f32) -> f32 {
    (1. - x * x).max(0.).powi(2)
}
fn ramp(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl FigureFrame {
    fn valid(self) -> bool {
        let [chest, waist, seat, thigh, calf] =
            [self.chest, self.waist, self.seat, self.thigh, self.calf].map(Vec3::from);
        let scale = self.scale();
        [chest, waist, seat, thigh, calf]
            .iter()
            .all(|v| v.is_finite())
            && (0.55..=1.65).contains(&scale)
            && [chest, seat, thigh, calf]
                .iter()
                .all(|v| v.x > waist.x + 0.02 * scale)
            && chest.z > waist.z + 0.045 * scale
            && seat.z < waist.z - 0.045 * scale
            && chest.y > waist.y + 0.075 * scale
            && waist.y > seat.y + 0.085 * scale
            && seat.y > thigh.y + 0.065 * scale
            && thigh.y > calf.y + 0.24 * scale
    }
    fn scale(self) -> f32 {
        (self.chest[1] - self.seat[1]) / 0.36
    }

    fn fields(self, p: Vec3) -> [Vec3; FIELDS.len()] {
        let s = self.scale();
        let relative = |v: Vec3| (v - Vec3::from(self.waist)) / s;
        let point = relative(p);
        let side = point.x.signum();
        let half = point.with_x(point.x.abs());
        let [chest, seat, thigh, calf] =
            [self.chest, self.seat, self.thigh, self.calf].map(|v| relative(v.into()));

        let c = half - chest;
        let cup = falloff(c.x / 0.097) * falloff(c.y / 0.126) * ramp((c.z + 0.107) / 0.089);
        let lateral = side * ramp(half.x / 0.038);
        let middle = falloff(half.y / 0.145) * falloff((half.x - 0.075).max(0.) / 0.117);
        let belly =
            falloff((half.y + 0.073) / 0.142) * falloff(half.x / 0.154) * ramp(half.z / 0.074);

        let back = half - seat;
        let rear =
            falloff(back.x / 0.132) * falloff(back.y / 0.151) * ramp((0.134 - back.z) / 0.101);
        // Scale in the cross section about each leg's own axis. A small
        // clearance at the inseam prevents the expanding inner legs crossing.
        let leg = |axis: Vec3, span: f32, width: f32| {
            let d = half - axis;
            let inset = if d.x < 0. { ramp(half.x / 0.052) } else { 1. };
            vec3(side * d.x * inset, 0., d.z) * falloff(d.y / span) * width
        };
        [
            vec3(lateral * 0.003, 0., 0.023) * cup,
            Vec3::Y * (0.014 * cup),
            Vec3::X * (lateral * 0.009 * cup),
            vec3(0., 0.004, (c.y * 0.20).clamp(-0.012, 0.012)) * cup,
            vec3(point.x * 0.12, 0., point.z * 0.105) * middle,
            vec3(0.003 * lateral, 0., 0.021) * belly,
            vec3(0.003 * lateral, 0., -0.022) * rear,
            leg(thigh, 0.169, 0.137),
            leg(calf, 0.16, 0.16),
        ]
        .map(|v| v * s)
    }
}

pub(super) fn add_sliders(
    frame: FigureFrame,
    pack: &mut BodyPack,
    body_vertices: usize,
) -> Result<()> {
    ensure!(
        frame.valid(),
        "figure_frame needs ordered landmarks in metres, positive X to one side and positive Z forward"
    );
    let regions = BodyRegionMask::TORSO
        .union(BodyRegionMask::UPPER_LEGS)
        .union(BodyRegionMask::LOWER_LEGS);
    let mut active = vec![false; body_vertices];
    for (quad, region) in pack.mesh.quads.iter().zip(&pack.mesh.face_regions) {
        if regions.contains(*region) {
            for &v in quad {
                if let Some(flag) = active.get_mut(v as usize) {
                    *flag = true;
                }
            }
        }
    }
    let points: Vec<_> = active
        .iter()
        .enumerate()
        .filter(|(_, yes)| **yes)
        .map(|(i, _)| (i, pack.mesh.positions[i]))
        .collect();
    for (key, surface) in [("chest", frame.chest), ("seat", frame.seat)] {
        ensure!(
            points
                .iter()
                .any(|(_, p)| p.distance(surface.into()) < 0.034 * frame.scale()),
            "figure_frame cannot find primary skin near the {key} landmark"
        );
    }
    let fields: Vec<_> = points
        .into_iter()
        .map(|(i, p)| (i, frame.fields(p)))
        .collect();
    let mut offsets = vec![Vec3::ZERO; pack.mesh.positions.len()];
    for (index, name) in FIELDS.iter().enumerate() {
        let key = format!("figure.{name}");
        ensure!(
            !pack.sliders.iter().any(|s| s.name == key)
                && !pack.morphs.iter().any(|m| m.name == key),
            "figure_frame would replace {key}"
        );
        for (i, v) in &fields {
            offsets[*i] = v[index];
        }
        let shape = MorphTargetDef::from_dense(&key, MorphCategory::Identity, &offsets, 1e-6);
        ensure!(
            !shape.deltas.is_empty(),
            "figure_frame has no vertices under {key}"
        );
        pack.morphs.push(shape);
        pack.sliders.push(SliderDef {
            name: key,
            min: -1.,
            max: 1.,
            default: 0.,
            rule: SliderRule::Contour,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const MODEL: FigureFrame = FigureFrame {
        chest: [0.062, 1.25, 0.15],
        waist: [0., 1.09, 0.03],
        seat: [0.08, 0.89, -0.104],
        thigh: [0.094, 0.71, 0.03],
        calf: [0.113, 0.32, -0.01],
    };

    #[test]
    fn shifts_stay_local_and_the_midline_does_not_split() {
        assert!(MODEL.valid());
        assert!(
            !FigureFrame {
                waist: MODEL.seat,
                ..MODEL
            }
            .valid()
        );
        let chest = MODEL.fields(MODEL.chest.into());
        assert!(chest[0].z > 0.02 && chest[1].y > 0.012 && chest[2].x > 0.);
        assert!(chest[4..].iter().all(|d| *d == Vec3::ZERO));
        for p in [
            vec3(0., 1.59, 0.11),
            vec3(0.11, 0.50, -0.03),
            vec3(-0.1, 0.080, 0.),
        ] {
            assert!(MODEL.fields(p).iter().all(|d| *d == Vec3::ZERO));
        }
        for y in 0..154 {
            let p = vec3(0., y as f32 * 0.01, 0.10);
            assert!(MODEL.fields(p).iter().all(|d| d.x == 0.));
        }
    }
    #[test]
    fn both_sides_grow_about_their_own_leg_and_away_from_the_seam() {
        let mirror = vec3(-1., 1., 1.);
        for p in [
            vec3(0.142, 0.71, 0.035),
            vec3(0.127, 0.32, -0.04),
            MODEL.chest.into(),
            MODEL.seat.into(),
        ] {
            let right = MODEL.fields(p);
            assert_eq!(MODEL.fields(mirror * p), right.map(|d| mirror * d));
        }
        assert!(MODEL.fields(vec3(0.158, 0.71, 0.02))[7].x > 0.007);
        assert!(MODEL.fields(vec3(0.012, 0.71, 0.02))[7].x.abs() < 0.002);
        assert!(MODEL.fields(vec3(0.14, 0.32, 0.02))[8].z > 0.003);
    }
}
