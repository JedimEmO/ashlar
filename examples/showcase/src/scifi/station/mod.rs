//! The space station's kit: what dresses a hand-written `Floorplan` into a
//! pressurised corridor and its cabins.
//!
//! A station section is a plain plan of rooms, walls and openings. The kit
//! stands in it: ribs every bay, chamfered light bays where wall meets
//! ceiling, cable trays, pipes, a handrail, a grating down the deck, sliding
//! bulkheads and hatches in the doorways, a bezel lining every viewport, and
//! the hull plates that close the section over and under. Each piece is a
//! [`Part`] on the slots of [`PALETTE`], authored in its own frame and
//! placed by the content step; [`parts`] lists every one, for the tests.
//!
//! The north-side pieces are authored with their wall at `+Z`; a south-side
//! one is the same part turned half a turn about `Y`.
//!
//! Each module answers its own materials through a `materials` function, and
//! [`materials`] chains them, so a module added later brings its own
//! definitions with it.

use std::f64::consts::FRAC_PI_2;

use ashlar::{
    Collision, Element, Geometry, MaterialDefinition, MaterialLibrary, ParamValue, Part, Pose,
    Surface, ValidationError,
};
use glam::{DMat3, DQuat, DVec3};

pub mod bridge;
pub mod cabin;
pub mod dock;
pub mod doors;
pub mod engineering;
pub mod exterior;
pub mod galley;
pub mod hull;
pub mod hydro;
pub mod structure;
pub mod viewport;

/// Slot to material key for every piece of the kit.
pub const PALETTE: [(&str, &str); 30] = [
    ("panel", "station:panel-hab"),
    ("panel-cabin", "station:panel-cabin"),
    ("ceiling", "station:ceiling"),
    ("deck", "station:deck-plate"),
    ("grating", "station:grating"),
    ("rib", "station:rib"),
    ("hazard", "station:hazard"),
    ("hazard-floor", "station:hazard-floor"),
    ("band", "station:band-hab"),
    ("hull", "station:hull"),
    ("glass", "station:viewport-glass"),
    ("light", "station:light-strip"),
    ("tray", "station:tray"),
    ("cable-black", "station:cable-black"),
    ("cable-red", "station:cable-red"),
    ("cable-blue", "station:cable-blue"),
    ("pipe-blue", "station:pipe-blue"),
    ("pipe-yellow", "station:pipe-yellow"),
    ("dark", "library:dark-recess"),
    ("lamp-red", "station:lamp-red"),
    ("lamp-green", "station:lamp-green"),
    ("lamp-warm", "station:lamp-warm"),
    ("screen", "station:screen"),
    ("seal", "station:seal"),
    ("guide", "station:guide-lens"),
    ("bezel", "station:bezel"),
    ("door", "station:door-leaf"),
    ("desk", "station:desk-top"),
    ("cushion", "station:seat-cushion"),
    ("valve", "station:valve"),
];

/// A box from `min` to `max`.
pub(crate) fn boxed(min: [f64; 3], max: [f64; 3]) -> Geometry {
    Geometry::cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]]).placed(Pose::at(min))
}

/// A box from `min` to `max` with its edges chamfered by `bevel`.
pub(crate) fn bevelled(min: [f64; 3], max: [f64; 3], bevel: f64) -> Geometry {
    Geometry::chamfered_cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]], bevel)
        .placed(Pose::at(min))
}

/// A box from `min` to `max` with every edge rounded by `radius`.
pub(crate) fn rounded(min: [f64; 3], max: [f64; 3], radius: f64) -> Geometry {
    Geometry::rounded_box(
        [max[0] - min[0], max[1] - min[1], max[2] - min[2]],
        radius,
        3,
    )
    .placed(Pose::at(min))
}

/// A solid element a walker collides with, as its bounds.
pub(crate) fn solid(id: &str, geometry: Geometry, slot: &str) -> Element {
    Element::new(id, geometry, slot).collision(Collision::Bounds)
}

/// The rotation that lays a profile drawn in `[z, y]` and extruded along `+Y`
/// so the profile's first axis runs along `+Z`, its second up `+Y` and the
/// extrusion along `+X`.
pub(crate) fn profile_along_x() -> DQuat {
    DQuat::from_mat3(&DMat3::from_cols(DVec3::Z, DVec3::X, DVec3::Y))
}

/// A profile in `[z, y]` extruded along `+X` from `x0` to `x1`.
pub(crate) fn along_x(profile: Vec<[f64; 2]>, x0: f64, x1: f64) -> Geometry {
    Geometry::extrude(profile, x1 - x0).placed(Pose::at([x0, 0.0, 0.0]).rotated(profile_along_x()))
}

/// A cylinder of `radius` lying along `+X` from `x0` to `x1`, its axis at
/// `[y, z]`.
pub(crate) fn rod_x(radius: f64, x0: f64, x1: f64, y: f64, z: f64, segments: u32) -> Geometry {
    Geometry::cylinder(radius, x1 - x0, segments)
        .placed(Pose::at([x0, y, z]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)))
}

/// A cylinder of `radius` standing out of a wall along `+Z` from `z0` to
/// `z1`, its axis at `[x, y]`.
pub(crate) fn rod_z(radius: f64, z0: f64, z1: f64, x: f64, y: f64, segments: u32) -> Geometry {
    Geometry::cylinder(radius, z1 - z0, segments)
        .placed(Pose::at([x, y, z0]).rotated(DQuat::from_rotation_x(FRAC_PI_2)))
}

/// A circle's points, for a swept cable or pipe.
pub(crate) fn circle(radius: f64, segments: u32) -> Vec<[f64; 2]> {
    (0..segments)
        .map(|k| {
            let a = std::f64::consts::TAU * f64::from(k) / f64::from(segments);
            [radius * a.cos(), radius * a.sin()]
        })
        .collect()
}

/// Every part of the kit, built once each, for the tests and the gallery.
///
/// # Errors
///
/// The first part that does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    let mut parts = structure::parts()?;
    parts.extend(doors::parts()?);
    parts.extend(viewport::parts()?);
    parts.extend(cabin::parts()?);
    parts.push(hull::hull(
        "station:hull-sample",
        &[hull::Plate {
            min: [0.0, 0.0],
            max: [6.0, 4.0],
            clear: 2.8,
            slab: 0.3,
        }],
        &[hull::Opening {
            at: [3.0, 1.45, 4.3],
            normal: [0.0, 0.0, 1.0],
            size: [1.4, 0.8],
        }],
    )?);
    parts.extend(galley::parts()?);
    parts.extend(hydro::parts()?);
    parts.extend(engineering::parts()?);
    parts.extend(dock::parts()?);
    parts.extend(bridge::parts()?);
    parts.extend(exterior::parts()?);
    Ok(parts)
}

/// A copy of `base` with each graph parameter of `params` set.
pub(crate) fn tuned(key: &str, params: &[(&str, ParamValue)]) -> MaterialDefinition {
    let mut definition = base().materials[key].clone();
    if let Surface::Graph(bake) = &mut definition.surface {
        for (name, value) in params {
            bake.params.insert((*name).into(), *value);
        }
    }
    definition
}

/// The default library the station's definitions start from, built once.
pub(crate) fn base() -> &'static MaterialLibrary {
    static BASE: std::sync::OnceLock<MaterialLibrary> = std::sync::OnceLock::new();
    BASE.get_or_init(ashlar_material::stdlib::materials)
}

/// Every station definition of every module of the kit.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    let mut out = structure::materials();
    out.extend(doors::materials());
    out.extend(viewport::materials());
    out.extend(cabin::materials());
    out.extend(hull::materials());
    out.extend(galley::materials());
    out.extend(hydro::materials());
    out.extend(engineering::materials());
    out.extend(dock::materials());
    out.extend(bridge::materials());
    out.extend(exterior::materials());
    out
}
