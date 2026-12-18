//! Small metalwork pinned to the fitted clothes. All measures in the
//! design itself are physical millimetres. The placement follows stature.
mod bench;
mod cape;
mod chain;
pub use chain::Necklace;
mod fit;

use crate::{BodyProfile, PanelMesh, WardrobeError, tailor::make_material_binding};
use ashlar_people::{BakedMesh, MaterialBinding};
use bench::Bench;
use glam::{Quat, Vec2, Vec3, vec3};
use serde::{Deserialize, Serialize};

/// Optional jewellery made with the torso piece. Each design is fitted
/// after the cut, so the maker can change the garment underneath.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Jewellery {
    /// Pinned to the upper front panel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brooch: Option<Brooch>,
    /// Chain with a coloured stone at its lowest link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub necklace: Option<Necklace>,
}

/// Finish for a clasp or setting, independent of the colour of armour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Alloy {
    /// Polished silver.
    Silver,
    /// Yellow gold.
    Gold,
    /// Worn copper alloy.
    Brass,
}

impl Alloy {
    fn binding(self) -> MaterialBinding {
        let (key, dye, roughness) = match self {
            Self::Silver => ("metal:forged_steel", [0.91, 0.934, 0.96], 0.22),
            Self::Gold => ("metal:gilded_bronze", [0.94, 0.58, 0.175], 0.24),
            Self::Brass => ("metal:gilded_bronze", [0.53, 0.269, 0.069], 0.34),
        };
        make_material_binding(key, dye, None, 0.94, roughness, 0.06)
    }
}

/// A motif worked in one metal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Motif {
    /// One stalk with alternating chased grains.
    Wheat,
    /// A double ring crossed by a single pin.
    Annular,
}

/// Placement of a clasp. Positive X is the wearer's left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brooch {
    /// Design to strike.
    pub motif: Motif,
    /// Alloy for both the ornament and its pin.
    pub metal: Alloy,
    /// Distance to the side from centre, and down from the collar
    /// (millimetres on a person 1.75 m tall).
    pub at_mm: [f32; 2],
    /// Actual size, independent of the wearer's stature.
    pub height_mm: f32,
    /// Counterclockwise turn looking at the wearer.
    pub turn_deg: f32,
    /// Gather a shoulder half-cape under this pin in place of its own clasp.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pins_cape: bool,
}

impl Jewellery {
    pub(crate) fn fit(
        self,
        profile: &BodyProfile<'_>,
        cloth: &[BakedMesh],
    ) -> Result<Vec<BakedMesh>, WardrobeError> {
        let mut pieces = Vec::new();
        if let Some(brooch) = self.brooch {
            pieces.push(brooch.fit(profile, cloth)?);
        }
        if let Some(necklace) = self.necklace {
            pieces.extend(necklace.fit(profile, cloth)?);
        }
        Ok(pieces)
    }
}

impl Brooch {
    fn seat(
        self,
        profile: &BodyProfile<'_>,
        cloth: &[BakedMesh],
    ) -> Result<(crate::PanelVertex, Vec3), WardrobeError> {
        let [x, down] = self.at_mm;
        if !(-145.0..=145.0).contains(&x)
            || !(0.0..=230.).contains(&down)
            || !(15.0..=110.).contains(&self.height_mm)
            || !(-180.0..=180.).contains(&self.turn_deg)
        {
            return Err(WardrobeError::Jewellery(
                "invalid brooch placement, height or angle",
            ));
        }
        let xy = Vec2::new(0., profile.collar_y()) + Vec2::new(x, -down) * (profile.height / 1750.);
        let axis = profile
            .torso_point(xy.y, std::f32::consts::FRAC_PI_2, 0.)
            .0
            .z;
        let (pin, normal) = fit::front(cloth, xy)
            .filter(|(point, _)| point.p.z > axis)
            .ok_or(WardrobeError::Jewellery("no front panel at the brooch pin"))?;
        Ok((pin, normal))
    }

    fn fit(
        self,
        profile: &BodyProfile<'_>,
        cloth: &[BakedMesh],
    ) -> Result<BakedMesh, WardrobeError> {
        let (pin, normal) = self.seat(profile, cloth)?;
        let frame = Quat::from_rotation_arc(Vec3::Z, normal)
            * Quat::from_rotation_z(self.turn_deg.to_radians());
        let mut bench = Bench {
            frame,
            pin,
            scale: self.height_mm / 70.,
            mesh: PanelMesh::default(),
        };
        // A pin passes through the cloth behind the centre of the ornament.
        bench.wire(vec3(0., 0., -1.), vec3(0., 0., 5.), 1.9);
        match self.motif {
            Motif::Wheat => wheat(&mut bench),
            Motif::Annular => annular(&mut bench),
        }
        Ok(bench.finish("jewellery_brooch", self.metal.binding()))
    }
}

fn wheat(b: &mut Bench) {
    b.wire(vec3(0., -32., 4.), vec3(0., 29., 4.), 1.75);
    b.bead(vec3(0., -32., 4.), vec3(2.1, 2.6, 2.1), 0.);
    for i in 0..5 {
        for side in [-1., 1.] {
            let y = -6. + i as f32 * 6.55 + side * 0.82;
            let angle = 0.86 - i as f32 * 0.084;
            let centre = vec3(side * 4.3, y, 5.);
            b.bead(centre, vec3(3.15, 6.5, 2.45), -angle * side);
            let tip = centre + vec3(side * angle.sin(), angle.cos(), 0.) * 5.;
            b.wire(tip, tip + vec3(side * 3.1, 6., 0.), 0.48);
        }
    }
    b.bead(vec3(0., 28., 4.), vec3(3.2, 6.7, 2.65), 0.);
    for side in [-1., 1.] {
        b.bead(
            vec3(5.8 * side, -15., 3.9),
            vec3(2.3, 13.1, 1.62),
            -0.47 * side,
        );
    }
    for y in [-25., -22.6] {
        b.bead(vec3(0., y, 5.), vec3(4.25, 1.5, 2.5), 0.21);
    }
}

fn annular(b: &mut Bench) {
    b.bezel(vec3(0., 0., 4.), 31.5, 31.5, 3.4);
    b.bezel(vec3(0., 0., 4.), 26., 26., 2.);
    b.wire(vec3(-31., 0., 6.), vec3(34., 0., 6.), 2.1);
    for side in [-1., 1.] {
        b.bead(vec3(0., 29. * side, 6.), vec3(6., 5., 3.5), 0.);
        b.bead(vec3(29. * side, 0., 6.), vec3(5., 6., 3.5), 0.);
    }
}
