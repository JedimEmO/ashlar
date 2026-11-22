//! A viewport: the bezel that lines a bare `Floorplan` window's reveal and
//! the pane set in it.
//!
//! Authored in the window's frame: the middle of the opening at the part
//! origin on the room's wall face, `X` along the wall, `Y` up and `+Z` into
//! the room, the wall running back to `-Z`.

use std::f64::consts::FRAC_PI_2;

use ashlar::{
    Collision, Element, Geometry, MaterialDefinition, ParamValue, Part, Pose, Profile2D,
    ValidationError,
};
use glam::DQuat;

use super::tuned;

/// How far the bezel's flange reaches round the opening on the room side.
const FLANGE: f64 = 0.15;
/// The radius of the bezel's inner corners.
pub const INNER_RADIUS: f64 = 0.12;
/// How far the pane stands back from the room's wall face.
pub const PANE_DEPTH: f64 = 0.19;

/// A profile in `[x, y]` extruded from `z0` back to `z1 < z0`.
fn back_from(profile: Profile2D, z0: f64, z1: f64) -> Geometry {
    Geometry::extrude_profile(profile, z0 - z1)
        .placed(Pose::at([0.0, 0.0, z0]).rotated(DQuat::from_rotation_x(-FRAC_PI_2)))
}

/// A viewport for an opening `size` across and up in a wall `wall` thick:
/// a liner through the reveal, rounded inside to [`INNER_RADIUS`], a flange
/// `FLANGE` wide round it on the room side, a dark gasket and the pane
/// [`PANE_DEPTH`] in. The pane is its own piece, so it draws blended. The
/// liner and the flange carry box proxies, so a walker who jumps onto a low
/// sill meets a solid opening and not the void past the pane: the liner's
/// fills the reveal, and the flange's closes the few centimetres a plan's
/// window cut leaves round the liner.
///
/// # Errors
///
/// What the part refuses.
pub fn viewport(id: &str, size: [f64; 2], wall: f64) -> Result<Part, ValidationError> {
    let [w, h] = size;
    let inner = [w - 0.1, h - 0.1];
    let hole = || Profile2D::rounded_rect(inner, INNER_RADIUS, 6);
    let liner = back_from(Profile2D::centered_rect([w, h]), 0.0, -wall).subtract(back_from(
        hole(),
        0.01,
        -wall - 0.01,
    ));
    let flange = back_from(
        Profile2D::rounded_rect([w + 2.0 * FLANGE, h + 2.0 * FLANGE], 0.05, 3),
        0.05,
        0.0,
    )
    .subtract(back_from(
        Profile2D::rounded_rect([inner[0] + 0.03, inner[1] + 0.03], INNER_RADIUS + 0.015, 6),
        0.06,
        -0.01,
    ));
    let gasket = back_from(
        Profile2D::rounded_rect([inner[0] + 0.02, inner[1] + 0.02], INNER_RADIUS + 0.01, 6),
        -PANE_DEPTH + 0.015,
        -PANE_DEPTH - 0.025,
    )
    .subtract(back_from(
        Profile2D::rounded_rect([inner[0] - 0.04, inner[1] - 0.04], INNER_RADIUS - 0.02, 6),
        -PANE_DEPTH + 0.025,
        -PANE_DEPTH - 0.035,
    ));
    let pane = back_from(
        Profile2D::rounded_rect([inner[0] - 0.02, inner[1] - 0.02], INNER_RADIUS - 0.01, 6),
        -PANE_DEPTH + 0.006,
        -PANE_DEPTH - 0.006,
    );
    Part::builder(id)
        .element(
            Element::new("liner", liner, "bezel")
                .interior()
                .collision(Collision::Bounds),
        )
        .element(
            Element::new("flange", flange, "bezel")
                .interior()
                .collision(Collision::Bounds),
        )
        .element(Element::new("gasket", gasket, "seal").interior())
        .element(Element::new("pane", pane, "glass").interior().standalone())
        .build()
}

/// The cabin's viewport.
///
/// # Errors
///
/// What the part refuses.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![viewport("station:viewport", [1.4, 0.8], 0.3)?])
}

/// The bezel's paint and the viewport's glass.
///
/// The glass is `library:viewport-glass`: greasy prints where faces and hands
/// have been and a streak of the room's light caught across it, over a pane
/// clear enough that the planet is seen and not veiled. Its emissive is the
/// room's light the glass catches; the graph's map puts it in the prints and
/// the streak alone, and the renderer scales it by the pane's cover.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    use ParamValue::{Color, Float};
    let mut glass = tuned(
        "library:viewport-glass",
        &[("smudge", Float(0.85)), ("streak", Float(0.7))],
    );
    glass.emissive = [0.9, 1.0, 1.0];
    vec![
        (
            "station:bezel".to_owned(),
            tuned(
                "library:painted-metal",
                &[("color", Color([0.18, 0.19, 0.20])), ("wear", Float(0.35))],
            ),
        ),
        ("station:viewport-glass".to_owned(), glass),
    ]
}
