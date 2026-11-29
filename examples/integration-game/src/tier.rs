//! What a frame may cost: the desktop's, or a browser's.
//!
//! The browser draws the frame the desktop draws, pass for pass. What it
//! cannot count on is the desktop's GPU: the page is opened on whatever the
//! visitor has. A [`Tier`] is where the game writes down what it draws
//! cheaper there, and each thing it changes is a setting of the library's
//! own, so nothing is hidden in a shader behind a `cfg`.
//!
//! Today that is two things. While the place is coming in, only the people
//! within 30 m are asked for, and the rest once the loading screen has gone,
//! where the desktop waits for everybody in range
//! ([`Tier::people_waited_for`]). The other is the `paint` look's filter. At the look's radius
//! of 8 the anisotropic filter reads 361 texels a pixel and tries each
//! against eight sectors. Its last pass took 1.1 ms of a frame at 1280 by
//! 800 on the workstation's RTX 4090 and 4.1 ms at 2560 by 1600, and a
//! middling GPU is five to ten times slower. [`Tier::Browser`] reads the
//! same kernel along its sectors' strips ([`AshlarPaintTaps::Spokes`]): the
//! same radius, so the same strokes, in a fifth of the time. A smaller
//! radius would cost less still and paint finer strokes, which is another
//! picture, so the tier leaves the radius alone.
//!
//! A browser build starts in [`Tier::Browser`] and a native one in
//! [`Tier::Desktop`]. `--tier browser` draws the browser's frame natively,
//! which is how the two are compared, and `?tier=desktop` gives a page the
//! desktop's.
//!
//! The handheld tier is something else: `SurfaceQuality::HANDHELD` changes
//! what a surface's shader does, and the two can be on together.
use ashlar_bevy::paint::{AshlarOilPaint, AshlarPaintMode, AshlarPaintTaps};
use bevy::prelude::*;

use crate::look::PaintLook;

/// What a frame may cost.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tier {
    /// Every look as it was written.
    #[default]
    Desktop,
    /// The same looks for a visitor's GPU: the paint read along its spokes.
    Browser,
}

impl Tier {
    /// The tier a build starts in: the browser's when it is compiled for
    /// one, the desktop's otherwise.
    #[must_use]
    pub const fn of_build() -> Self {
        if cfg!(target_arch = "wasm32") {
            Self::Browser
        } else {
            Self::Desktop
        }
    }

    /// `"desktop"` or `"browser"`; `None` for any other name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "desktop" => Some(Self::Desktop),
            "browser" => Some(Self::Browser),
            _ => None,
        }
    }

    /// The name [`Tier::parse`] reads back.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Browser => "browser",
        }
    }

    /// A look's oil paint at this tier. Only the anisotropic filter has
    /// spokes; the classic one is drawn as written.
    #[must_use]
    pub fn oil(self, oil: AshlarOilPaint) -> AshlarOilPaint {
        match (self, oil.mode) {
            (Self::Browser, AshlarPaintMode::Anisotropic) => oil.with_taps(AshlarPaintTaps::Spokes),
            _ => oil,
        }
    }

    /// How far from the camera somebody may be and still be asked for while
    /// the place is coming in, metres, and so hold the loading screen; `None`
    /// asks for everybody near enough to be spawned. A browser fetches each
    /// person over the network, a few megabytes each, so it asks for those
    /// within 30 m, shows the place, and only then asks for the rest. The
    /// desktop reads them from disk and waits for all of them, which is also
    /// what a still needs.
    #[must_use]
    pub const fn people_waited_for(self) -> Option<f32> {
        match self {
            Self::Desktop => None,
            Self::Browser => Some(30.0),
        }
    }

    /// A look's paint at this tier: its oil paint by [`Tier::oil`], its
    /// outline and tilt shift as written.
    #[must_use]
    pub fn paint(self, paint: PaintLook) -> PaintLook {
        PaintLook {
            oil: paint.oil.map(|oil| self.oil(oil)),
            ..paint
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::Look;

    #[test]
    fn the_desktop_draws_every_look_as_written() {
        for look in [Look::plain(), Look::soft(), Look::heavy(), Look::paint()] {
            assert_eq!(Tier::Desktop.paint(look.paint), look.paint, "{}", look.name);
        }
    }

    #[test]
    fn the_browser_keeps_the_paint_and_reads_its_spokes() {
        let written = Look::paint().paint;
        let drawn = Tier::Browser.paint(written);
        let (written_oil, drawn_oil) = (
            written.oil.expect("the paint look paints"),
            drawn.oil.expect("and in a browser too"),
        );
        assert_eq!(drawn_oil.taps, AshlarPaintTaps::Spokes);
        // The stroke is the radius, the sharpness and the face's share, and
        // none of them moves.
        assert_eq!(drawn_oil.with_taps(AshlarPaintTaps::Kernel), written_oil);
        assert_eq!(drawn.outline, written.outline);
        assert_eq!(drawn.tilt_shift, written.tilt_shift);
        // A look with no paint has none in a browser either.
        assert_eq!(Tier::Browser.paint(Look::soft().paint), PaintLook::NONE);
    }

    #[test]
    fn a_tier_is_read_back_by_its_name() {
        for tier in [Tier::Desktop, Tier::Browser] {
            assert_eq!(Tier::parse(tier.name()), Some(tier));
        }
        assert_eq!(Tier::parse("phone"), None);
    }
}
