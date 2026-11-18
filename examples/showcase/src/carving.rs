//! Carved stone sculpted as signed distance fields: the keep's gargoyle.
//!
//! A gargoyle is not masonry. It has no faces to extrude and no edges to
//! chamfer, so it is authored as a field of blended ellipsoids, cones and
//! capsules, and the kernel meshes the field's zero set into a closed solid.
//! From there it is an ordinary solid: it is bored by its spout and fused
//! with the parapet by the roof's merge group.

use ashlar::glam::DQuat;
use ashlar::{Axis, Element, Geometry, Part, Pose, Sdf, UvMode, ValidationError};

/// The lattice spacing the gargoyle is meshed at, in metres.
///
/// The kernel's level set makes about `5.3 * area / edge²` triangles, and the
/// beast with its tail block is about 1.4 m², so 0.028 m is about 7,400
/// triangles with the bore. The horn tips are 2 cm in radius, under the edge;
/// they still mesh, but rounder. The first level of detail meshes at twice
/// this, 0.056 m.
pub const GARGOYLE_EDGE: f64 = 0.028;

/// The gargoyle's field in its own frame: +Z out of the wall, Y up, origin on
/// the wall face at the foot of the spout. About 0.75 m out, 0.36 m wide, 0.42 m tall.
///
/// A hunched body leans out of the wall with its forelegs braced under it and
/// its wings folded along its flanks; the head carries a brow, two horns and a
/// snout the spout is bored through. Every paired feature is authored on the +X
/// side and folded across `x = 0`. A fine value noise over the whole field
/// stands for the mason's tooling.
#[must_use]
pub fn gargoyle_field() -> Sdf {
    Sdf::smooth_union(
        [
            // Torso.
            Sdf::round_cone([0.0, 0.0, -0.05], [0.0, 0.04, 0.42], 0.15, 0.10),
            // Shoulders.
            Sdf::ellipsoid([0.0, 0.10, 0.12], [0.17, 0.12, 0.16]),
            // Head.
            Sdf::ellipsoid([0.0, 0.10, 0.55], [0.09, 0.10, 0.11]),
            // Snout.
            Sdf::round_cone([0.0, 0.07, 0.60], [0.0, 0.04, 0.74], 0.065, 0.045),
            // Brow.
            Sdf::capsule([-0.06, 0.17, 0.58], [0.06, 0.17, 0.58], 0.03),
            // Horns.
            Sdf::round_cone([0.05, 0.17, 0.52], [0.10, 0.28, 0.46], 0.028, 0.02)
                .folded(Axis::X, 0.0),
            // Forelegs.
            Sdf::round_cone([0.09, 0.02, 0.30], [0.11, -0.12, 0.40], 0.05, 0.035)
                .folded(Axis::X, 0.0),
            // Paws.
            Sdf::ellipsoid([0.11, -0.14, 0.42], [0.05, 0.03, 0.06]).folded(Axis::X, 0.0),
            // Folded wings, lying along the flanks and falling back toward
            // the wall from the shoulders.
            Sdf::ellipsoid([0.0, 0.0, 0.0], [0.035, 0.11, 0.21])
                .posed(
                    Pose::at([0.14, 0.13, 0.10])
                        .rotated(DQuat::from_rotation_z(0.35) * DQuat::from_rotation_x(-0.3)),
                )
                .folded(Axis::X, 0.0),
        ],
        0.04,
    )
    .displaced(0.006, 0.05, 3, 7)
}

/// The part `id`: one element "gargoyle" in slot "dressed",
/// [`UvMode::Triplanar`]: the beast of [`gargoyle_field`] blended with a
/// 0.34 x 0.30 x 0.36 m tail block that runs 0.32 m into the wall, meshed at
/// [`GARGOYLE_EDGE`] and bored by a 22 mm spout channel along +Z.
///
/// The tail block is a rounded box in the field, not a cuboid unioned by the
/// kernel. Unioned, the block's flat faces cross the lattice surface at
/// grazing angles and leave slivers narrower than ten micrometres; blended,
/// the beast grows out of its block with a fillet and the only boolean is the
/// bore. The bore's faces are cut faces in the same slot, so the spout reads
/// dark in the snout without a material of its own.
///
/// The element is judged as 0.6 m across by the level-of-detail ladder: the
/// first level keeps the whole beast at twice the edge, and the second leaves
/// it out. Without that size the first level's thin rule would strip every
/// member under 0.35 m and leave a headless lump.
///
/// # Errors
///
/// A [`ValidationError`] if the part does not validate, which for this
/// recipe would be a bug.
pub fn gargoyle(id: &str) -> Result<Part, ValidationError> {
    let field = Sdf::smooth_union(
        [
            gargoyle_field(),
            Sdf::round_box([0.0, 0.02, -0.14], [0.17, 0.15, 0.18], 0.03),
        ],
        0.03,
    );
    let spout = Geometry::cylinder(0.022, 1.2, 16).placed(
        Pose::at([0.0, 0.04, -0.3]).rotated(DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)),
    );
    Part::builder(id)
        .element(
            Element::new(
                "gargoyle",
                Geometry::sdf(field, GARGOYLE_EDGE).subtract(spout),
                "dressed",
            )
            .cut_material("dressed")
            .uv(UvMode::Triplanar)
            .lod_size(0.6),
        )
        .build()
}
