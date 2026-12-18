//! Bind-space measurements common to the face controls and the skin bake.
use glam::{Vec3, vec3};
use serde::{Deserialize, Serialize};

/// Measurements of an upright face looking along +Z, in metres in the pack's bind.
/// Measure the eyes at the centres of the eyeballs. Measure the other heights
/// vertically down from the line through those centres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceFrame {
    /// Midpoint of the eyes.
    pub eyes: [f32; 3],
    /// Separation of the eyes.
    pub span: f32,
    /// Drop to the tip of the nose.
    pub nose: f32,
    /// Drop to the line where the lips meet.
    pub mouth: f32,
    /// Drop to the underside of the chin.
    pub chin: f32,
}

// Millimetres on a face with a 60 mm eye separation. The drops distinguish
// a tall midface from a long chin. Map each interval separately and put a
// displacement back into the character's scale only once.
impl FaceFrame {
    /// Whether these measurements are finite and in plausible proportion.
    #[must_use]
    pub fn valid(self) -> bool {
        Vec3::from(self.eyes).is_finite()
            && (0.02..=0.2).contains(&self.span)
            && (0.2..=1.2).contains(&(self.nose / self.span))
            && (0.15..=1.).contains(&((self.mouth - self.nose) / self.span))
            && (0.25..=1.5).contains(&((self.chin - self.mouth) / self.span))
    }

    /// Coordinates in millimetres on a face with 60 mm between the eyes.
    /// Geometry and texture passes must agree on these coordinates.
    #[must_use]
    pub fn point(self, at: Vec3) -> Vec3 {
        let relative = at - Vec3::from(self.eyes);
        let d = -relative.y;
        let drop = if d < 0. {
            d * 60. / self.span
        } else if d < self.nose {
            d * 36. / self.nose
        } else if d < self.mouth {
            36. + (d - self.nose) * 33. / (self.mouth - self.nose)
        } else {
            69. + (d - self.mouth) * 46. / (self.chin - self.mouth)
        };
        vec3(
            relative.x * 60. / self.span,
            -drop,
            relative.z * 60. / self.span,
        )
    }
}

mod moves;
pub(crate) use moves::Motion;

impl FaceFrame {
    /// Optional weathering, scars and cosmetics carried in the skin maps.
    /// Signed marks select a cheek by sign. A negative lip stain removes
    /// some of the redness already present in the source map.
    pub fn finishes() -> impl Iterator<Item = crate::SliderDef> {
        [
            ("skin.weather", 0.),
            ("skin.flush", 0.),
            ("skin.circles", 0.),
            ("skin.stubble", 0.),
            ("skin.scar", -1.),
            ("skin.mole", -1.),
            ("skin.kohl", 0.),
            ("skin.rouge", 0.),
            ("skin.lip_stain", -1.),
        ]
        .into_iter()
        .map(|(name, min)| crate::SliderDef {
            name: name.to_owned(),
            min,
            max: 1.,
            default: 0.,
            rule: crate::SliderRule::Complexion,
        })
    }

    /// Each measured control's short name and offset in metres at a bind
    /// point. Evaluate the same field on every skin island, brow and lash.
    pub fn controls(
        self,
    ) -> impl ExactSizeIterator<Item = (&'static str, impl Fn(Vec3) -> Vec3 + Copy)> {
        moves::fields()
            .map(move |(name, field)| (name, move |p| field(self.point(p)) * (self.span / 60.)))
    }
}
