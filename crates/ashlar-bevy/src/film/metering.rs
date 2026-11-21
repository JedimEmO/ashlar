//! Metering bounded around the exposure a camera already has.
//!
//! Bevy's `AutoExposure` meters a frame to middle grey, which is right for a
//! camera with no idea of the light and wrong for one whose exposure a game
//! already scripts: it would lift a night to grey and pull a lit room down to
//! the street. [`AshlarMetering`] gives Bevy a compensation curve that undoes
//! that. A frame as bright as `reference` is left alone, and one brighter or
//! darker is moved a `share` of the way back, by at most `darker` or
//! `brighter` stops.
//!
//! Bevy's target is `curve(l) - l` for a frame whose mean log2 luminance is
//! `l`, so the curve is `l + offset(l)`. Bevy reads it from a 256-entry 8-bit
//! table, which rounds `l` down to a step of 8/255 of a stop over the
//! histogram's range: the offset is off by at most 0.03 of a stop, darker.

use bevy::{
    asset::RenderAssetUsages,
    math::{cubic_splines::LinearSpline, vec2},
    post_process::auto_exposure::{
        AutoExposure, AutoExposureCompensationCurve, AutoExposureCompensationCurveError,
    },
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

/// The histogram's range of log2 luminance, which is also the curve's.
pub(crate) const RANGE: [f32; 2] = [-6.0, 2.0];

/// The share of the frame's half-diagonal the mask is whole inside.
const MASK_WHOLE: f32 = 0.25;
/// The mask's weight at the corners.
const MASK_CORNER: f32 = 0.35;
/// The mask's side in texels.
const MASK_SIZE: u32 = 32;

/// Metering bounded around the exposure the camera already has: Bevy's
/// `AutoExposure` with a compensation curve so that a frame whose mean log2
/// luminance is `l` gets `clamp(share × (reference − l), −darker, brighter)`
/// stops, centre-weighted, over a histogram range of −6..=2.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AshlarMetering {
    /// The mean log2 luminance, after the camera's own exposure, that the
    /// metering leaves alone.
    pub reference: f32,
    /// How much of the way from a frame's brightness back to `reference` it
    /// goes, 0..=1.
    pub share: f32,
    /// The most stops it takes away (a bright window from a dark room).
    pub darker: f32,
    /// The most stops it adds (a dark doorway from the street).
    pub brighter: f32,
    /// Stops a second toward a brighter frame and toward a darker one.
    pub speed: [f32; 2],
}

impl AshlarMetering {
    /// The stops added to a frame whose mean log2 luminance is `log_luminance`.
    #[must_use]
    pub fn offset(&self, log_luminance: f32) -> f32 {
        let moved = self.share.clamp(0.0, 1.0) * (self.reference - log_luminance);
        moved.clamp(-self.darker.max(0.0), self.brighter.max(0.0))
    }

    /// The curve Bevy is given: `l + offset(l)` over −6..=2 as a `LinearSpline`
    /// of five points: the ends, the reference, and the two places the offset
    /// stops growing.
    ///
    /// # Errors
    /// Bevy's, if the curve is not one it accepts.
    pub fn curve(
        &self,
    ) -> Result<AutoExposureCompensationCurve, AutoExposureCompensationCurveError> {
        AutoExposureCompensationCurve::from_curve(LinearSpline::new(
            self.knees()
                .into_iter()
                .map(|l| vec2(l, l + self.offset(l))),
        ))
    }

    /// The log luminances the curve bends at, inside the range, in order.
    fn knees(&self) -> Vec<f32> {
        let share = self.share.clamp(0.0, 1.0);
        let mut knees = vec![RANGE[0], RANGE[1], self.reference];
        if share > 0.0 {
            knees.push(self.reference - self.brighter.max(0.0) / share);
            knees.push(self.reference + self.darker.max(0.0) / share);
        }
        let mut inside: Vec<f32> = knees
            .into_iter()
            .filter(|l| l.is_finite())
            .map(|l| l.clamp(RANGE[0], RANGE[1]))
            .collect();
        inside.sort_by(f32::total_cmp);
        inside.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        inside
    }

    /// Bevy's settings for this metering with `curve` and `mask`: at the
    /// metering's own speeds, or at once while `settle` is set.
    pub(crate) fn auto_exposure(
        &self,
        curve: Handle<AutoExposureCompensationCurve>,
        mask: Handle<Image>,
        settle: bool,
    ) -> AutoExposure {
        let (brighten, darken, distance) = self.speeds(settle);
        AutoExposure {
            range: RANGE[0]..=RANGE[1],
            filter: 0.10..=0.90,
            speed_brighten: brighten,
            speed_darken: darken,
            exponential_transition_distance: distance,
            metering_mask: mask,
            compensation_curve: curve,
        }
    }

    /// Bevy's `speed_brighten`, `speed_darken` and
    /// `exponential_transition_distance`. Settled, 60 stops a second over a
    /// distance of one makes a frame's step the whole difference up to a stop
    /// at 60 Hz.
    pub(crate) fn speeds(&self, settle: bool) -> (f32, f32, f32) {
        if settle {
            (SETTLED_SPEED, SETTLED_SPEED, 1.0)
        } else {
            (self.speed[0], self.speed[1], 1.5)
        }
    }
}

/// Stops a second while a camera settles.
pub(crate) const SETTLED_SPEED: f32 = 60.0;

/// The one centre-weighted mask every metered camera shares.
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct MeteringMask(pub(crate) Handle<Image>);

/// The mask's weight at `r`, the distance from the centre as a share of the
/// half-diagonal: whole inside a quarter, falling to [`MASK_CORNER`] at the
/// corners.
fn mask_weight(r: f32) -> f32 {
    let t = ((r - MASK_WHOLE) / (1.0 - MASK_WHOLE)).clamp(0.0, 1.0);
    let smooth = t * t * (3.0 - 2.0 * t);
    1.0 + (MASK_CORNER - 1.0) * smooth
}

/// The mask as an `R8Unorm` image, `MASK_SIZE` texels a side.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "texel indices under 32 and weights in 0..=1"
)]
pub(crate) fn mask_image() -> Image {
    let size = MASK_SIZE as f32;
    let half_diagonal = std::f32::consts::FRAC_1_SQRT_2;
    let mut data = Vec::with_capacity((MASK_SIZE * MASK_SIZE) as usize);
    for y in 0..MASK_SIZE {
        for x in 0..MASK_SIZE {
            let u = (x as f32 + 0.5) / size - 0.5;
            let v = (y as f32 + 0.5) / size - 0.5;
            let r = u.hypot(v) / half_diagonal;
            data.push((mask_weight(r) * 255.0).round() as u8);
        }
    }
    Image::new(
        Extent3d {
            width: MASK_SIZE,
            height: MASK_SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::R8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// Makes the mask once, if the app has images.
pub(crate) fn make_mask(app: &mut App) {
    let world = app.world_mut();
    if world
        .get_resource::<MeteringMask>()
        .is_some_and(|mask| mask.0 != Handle::default())
    {
        return;
    }
    let Some(mut images) = world.get_resource_mut::<Assets<Image>>() else {
        return;
    };
    let mask = images.add(mask_image());
    world.insert_resource(MeteringMask(mask));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mask_is_whole_in_the_middle_and_a_third_at_the_corners() {
        assert!((mask_weight(0.0) - 1.0).abs() < 1e-6);
        assert!((mask_weight(MASK_WHOLE) - 1.0).abs() < 1e-6);
        assert!((mask_weight(1.0) - MASK_CORNER).abs() < 1e-6);
        let image = mask_image();
        let data = image.data.as_ref().expect("the mask has its texels");
        assert_eq!(data.len(), 32 * 32);
        let centre = data[16 * 32 + 16];
        let corner = data[0];
        assert!(centre > 250, "{centre}");
        assert!((85..=95).contains(&corner), "{corner}");
    }

    #[test]
    fn the_knees_are_in_order_and_inside_the_range() {
        let metering = AshlarMetering {
            reference: -2.5,
            share: 0.5,
            darker: 1.0,
            brighter: 0.5,
            speed: [2.0, 1.0],
        };
        assert_eq!(metering.knees(), vec![-6.0, -3.5, -2.5, -0.5, 2.0]);
        let flat = AshlarMetering {
            share: 0.0,
            ..metering
        };
        assert_eq!(flat.knees(), vec![-6.0, -2.5, 2.0]);
    }
}
