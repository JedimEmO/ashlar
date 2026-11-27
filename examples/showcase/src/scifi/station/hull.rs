//! The hull: the plates that close a station section over its ceilings and
//! under its slab, the ribs that run across them outside, and a bezel ring
//! round every viewport on the outer face.
//!
//! A one-storey `Floorplan` hangs a 2 cm ceiling in each room and nothing
//! over it, so without a roof the void would show through every join. The
//! hull is what closes it, and in a world with no ground it is the chunk's
//! ground as well.

use std::f64::consts::FRAC_PI_2;

use ashlar::{
    Element, Geometry, MaterialDefinition, ParamValue, Part, Pose, Profile2D, ValidationError,
};
use glam::{DQuat, DVec3};

use super::{boxed, tuned};

/// How far a plate reaches past a section's outer outline.
pub const OVERHANG: f64 = 0.3;
/// A plate's thickness.
pub const PLATE: f64 = 0.3;
/// The pitch of the ribs across the plates.
pub const RIB_PITCH: f64 = 2.4;
/// How high a rib stands off its plate.
pub const RIB_HEIGHT: f64 = 0.15;

/// One section's plates: its outer outline in plan, its clear height and
/// its slab's thickness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    /// The outline's least corner, `[x, z]`.
    pub min: [f64; 2],
    /// Its greatest corner.
    pub max: [f64; 2],
    /// The rooms' clear height over the deck at `y = 0`.
    pub clear: f64,
    /// The slab's thickness under the deck.
    pub slab: f64,
}

/// A viewport on an outer wall face, for its bezel ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    /// The opening's middle on the outer face.
    pub at: [f64; 3],
    /// The outward normal of that face, along `X` or `Z`.
    pub normal: [f64; 3],
    /// The opening's width and height.
    pub size: [f64; 2],
}

/// The hull over `plates` with a bezel ring round each of `openings`.
///
/// Each plate's roof runs from the ceiling's top (`clear + 0.02`) up
/// [`PLATE`], and its belly from the slab's underside down [`PLATE`], both
/// [`OVERHANG`] past the outline. Ribs 0.2 m wide and [`RIB_HEIGHT`] high
/// cross each at [`RIB_PITCH`]. Every piece is exterior and `far`, so no
/// level of detail opens the section to the void.
///
/// # Errors
///
/// What the part refuses.
pub fn hull(id: &str, plates: &[Plate], openings: &[Opening]) -> Result<Part, ValidationError> {
    let mut part = Part::builder(id);
    for (k, plate) in plates.iter().enumerate() {
        let lo = [plate.min[0] - OVERHANG, plate.min[1] - OVERHANG];
        let hi = [plate.max[0] + OVERHANG, plate.max[1] + OVERHANG];
        let roof = plate.clear + 0.02;
        let belly = -plate.slab;
        part = part
            .element(
                Element::new(
                    format!("roof-{k}"),
                    boxed([lo[0], roof, lo[1]], [hi[0], roof + PLATE, hi[1]]),
                    "hull",
                )
                .far(),
            )
            .element(
                Element::new(
                    format!("belly-{k}"),
                    boxed([lo[0], belly - PLATE, lo[1]], [hi[0], belly, hi[1]]),
                    "hull",
                )
                .far(),
            );
        let mut ribs = Vec::new();
        let mut x = (lo[0] / RIB_PITCH).ceil() * RIB_PITCH;
        while x <= hi[0] - 0.1 {
            ribs.push(boxed(
                [x - 0.1, roof + PLATE, lo[1]],
                [x + 0.1, roof + PLATE + RIB_HEIGHT, hi[1]],
            ));
            ribs.push(boxed(
                [x - 0.1, belly - PLATE - RIB_HEIGHT, lo[1]],
                [x + 0.1, belly - PLATE, hi[1]],
            ));
            x += RIB_PITCH;
        }
        if !ribs.is_empty() {
            part = part
                .element(Element::new(format!("ribs-{k}"), Geometry::union_all(ribs), "rib").far());
        }
    }
    for (k, opening) in openings.iter().enumerate() {
        let [w, h] = opening.size;
        let ring =
            Geometry::extrude_profile(Profile2D::rounded_rect([w + 0.3, h + 0.3], 0.1, 4), 0.08)
                .subtract(
                    Geometry::extrude_profile(
                        Profile2D::rounded_rect([w - 0.02, h - 0.02], 0.1, 4),
                        0.1,
                    )
                    .placed(Pose::at([0.0, -0.01, 0.0])),
                );
        // The ring's extrusion runs along `+Y`; a quarter turn about `X` puts
        // it along `+Z`, then a turn about `Y` faces it along the normal.
        let normal = DVec3::from_array(opening.normal);
        let turn = DQuat::from_rotation_arc(DVec3::Z, normal);
        let pose = Pose::at(opening.at).rotated(turn * DQuat::from_rotation_x(FRAC_PI_2));
        part = part.element(Element::new(format!("bezel-{k}"), ring.placed(pose), "bezel").far());
    }
    part.build()
}

/// What the hull's plating's UVs are scaled by, on the skin, the hull and
/// the shuttle alike: the graph's two-metre repeat drawn at about four and
/// a half metres, where its own half-metre panels read as brickwork.
pub const PANEL_SCALE: [f64; 2] = [0.45, 0.45];

/// A lit room's light through a viewport, seen from outside, linear:
/// what [`materials`] gives `station:window-lit` to glow with by day. It
/// is about what the room seen through the pane comes to from outside, at
/// the outside's exposure, a little brighter so the pane reads as lit.
pub const WINDOW_LIT: [f32; 3] = [4.0, 4.4, 4.8];

/// The hull's plating; the skin's panels over the walls, a shade paler and
/// less worn; and the glow of a viewport seen from far off.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    use ParamValue::{Color, Float};
    let mut lit = super::base().materials["library:emissive-strip"].clone();
    lit.base_color = [0.05, 0.05, 0.05];
    lit.emissive = WINDOW_LIT;
    vec![
        (
            "station:hull".to_owned(),
            tuned(
                "library:hull-plating",
                &[("color", Color([0.55, 0.56, 0.58])), ("wear", Float(0.3))],
            ),
        ),
        (
            "station:hull-panel".to_owned(),
            tuned(
                "library:hull-plating",
                &[("color", Color([0.66, 0.67, 0.68])), ("wear", Float(0.22))],
            ),
        ),
        ("station:window-lit".to_owned(), lit),
    ]
}
