//! The game's own parts: an adobe cottage and a lamp post, and the green
//! that places three cottages round a lamp.
//!
//! Everything else the settlement places comes from a kit crate. These two
//! stay here to show a game authoring parts of its own beside one.
use std::f64::consts::PI;

use anyhow::Result;
use ashlar::{
    Binding, Building, Collision, Element, Geometry, Instance, ParamValue, Part, Pose, Room,
    glam::DQuat,
};

/// Where each cottage of the green stands in the green's frame, its lamp at
/// the origin: `x`, `z`, the turn about `+Y` and the adobe colour.
pub const COTTAGES: [(f64, f64, f64, [f32; 3]); 3] = [
    (-10.0, 2.0, 0.4, [0.46, 0.30, 0.17]),
    (4.0, 4.0, -0.3, [0.30, 0.27, 0.24]),
    (-3.0, -10.0, PI, [0.52, 0.40, 0.24]),
];

/// The middle of a cottage's door along its front, in the cottage's frame:
/// the front is the `z = 0` face and the door opens through it toward `-Z`.
pub const DOOR: [f64; 2] = [3.0, 0.0];

/// A cottage: adobe walls with a door and two windows cut through them, a
/// chimney, sills, a floor, a pitched roof of clay tiles, and glass. The
/// door's cutter is a portal, so a game knows where the way in is.
///
/// The part is collated: each placement cooks to one piece per material slot,
/// cut and side instead of one per element. The chimney joins the walls'
/// piece and its cap joins the sills', while the glass, which is standalone,
/// stays a piece of its own so a game can still find and swap it. A kit part
/// placed hundreds of times is where that pays, because past a few thousand
/// pieces in view it is the pieces that cost the frame.
///
/// # Errors
///
/// The part does not validate.
pub fn cottage() -> Result<Part> {
    let walls = Geometry::cuboid([6.0, 3.0, 5.0])
        .subtract(
            Geometry::cuboid([5.4, 3.2, 4.4])
                .placed(Pose::at([0.3, 0.2, 0.3]))
                .union(Geometry::cuboid([1.2, 1.2, 0.5]).placed(Pose::at([0.8, 1.1, -0.1])))
                .union(Geometry::cuboid([1.2, 1.2, 0.5]).placed(Pose::at([4.0, 1.1, -0.1]))),
        )
        .subtract(
            Geometry::cuboid([1.0, 2.1, 0.6])
                .placed(Pose::at([2.5, 0.2, -0.15]))
                .portal("door"),
        );
    // A gable profile in X/Z-as-height, extruded along the cottage's depth.
    let roof = Geometry::extrude([[-0.4, 0.0], [6.4, 0.0], [3.0, 2.2]], 5.8).placed(
        // A quarter turn about X stands the profile up and runs it along -Z,
        // so it starts at the back eave and ends at the front one.
        Pose::at([0.0, 3.0, 5.4]).rotated(DQuat::from_rotation_x(-PI / 2.0)),
    );
    Ok(Part::builder("village:cottage")
        .element(
            Element::new("walls", walls, "wall")
                .cut_material("trim")
                .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "floor",
                Geometry::cuboid([5.4, 0.2, 4.4]).placed(Pose::at([0.3, 0.0, 0.3])),
                "floor",
            )
            .interior(),
        )
        .element(Element::new("roof", roof, "roof").collision(Collision::Hull))
        // Up through one slope of the roof, to about a metre above it.
        .element(Element::new(
            "chimney",
            Geometry::cuboid([0.6, 2.0, 0.6]).placed(Pose::at([4.5, 3.0, 3.0])),
            "wall",
        ))
        .element(Element::new(
            "chimney-cap",
            Geometry::cuboid([0.8, 0.12, 0.8]).placed(Pose::at([4.4, 5.0, 2.9])),
            "trim",
        ))
        .element(Element::new(
            "sills",
            Geometry::union_all([
                Geometry::cuboid([1.4, 0.1, 0.3]).placed(Pose::at([0.7, 1.0, -0.2])),
                Geometry::cuboid([1.4, 0.1, 0.3]).placed(Pose::at([3.9, 1.0, -0.2])),
            ]),
            "trim",
        ))
        .element(
            Element::new(
                "glass",
                Geometry::union_all([
                    Geometry::cuboid([1.2, 1.2, 0.03]).placed(Pose::at([0.8, 1.1, 0.14])),
                    Geometry::cuboid([1.2, 1.2, 0.03]).placed(Pose::at([4.0, 1.1, 0.14])),
                ]),
                "glass",
            )
            .standalone(),
        )
        .collated()
        .build()?)
}

/// A lamp post with a lit head, collated like the cottage.
///
/// # Errors
///
/// The part does not validate.
pub fn lamp() -> Result<Part> {
    Ok(Part::builder("village:lamp")
        .element(
            Element::new("post", Geometry::cylinder(0.08, 3.2, 16), "trim")
                .collision(Collision::Bounds),
        )
        .element(Element::new(
            "light",
            Geometry::cylinder(0.22, 0.12, 16).placed(Pose::at([0.0, 3.2, 0.0])),
            "light",
        ))
        .collated()
        .build()?)
}

/// Three cottages round a lamp, each in its own adobe colour, placed as
/// [`COTTAGES`] says.
///
/// # Errors
///
/// A part or the assembly does not validate.
pub fn village() -> Result<Building> {
    let mut builder = Building::builder("village:green")
        .part(cottage()?)
        .part(lamp()?)
        .material("wall", "library:adobe")
        .material("trim", "library:formed-concrete")
        .material("floor", "library:wood-floor")
        .material("roof", "library:clay-roof-tiles")
        .material("glass", "library:glass")
        .material("light", "library:emissive-strip")
        .instance(Instance::new("lamp", "village:lamp").placed(Pose::at([0.0, 0.0, 0.0])));
    // Earth colours in linear albedo, around the library's own 0.38, 0.26,
    // 0.15: a sunlit wall reads several times brighter than its albedo, so
    // three pale colours all come out a similar off-white.
    for (index, (x, z, turn, colour)) in COTTAGES.into_iter().enumerate() {
        let id = format!("cottage-{index}");
        builder = builder
            .instance(
                Instance::new(&id, "village:cottage")
                    .placed(Pose::at([x, 0.0, z]).rotated(DQuat::from_rotation_y(turn)))
                    // A binding with parameters is a material of its own; the
                    // content step bakes one set per distinct colour.
                    .binding(
                        "wall",
                        Binding::new("library:adobe").param("color", ParamValue::Color(colour)),
                    ),
            )
            .room(
                Room::new(format!("{id}/room"), [5.4, 2.6, 4.4])
                    .placed(
                        Pose::at([x, 0.0, z])
                            .rotated(DQuat::from_rotation_y(turn))
                            .compose(Pose::at([0.3, 0.2, 0.3])),
                    )
                    .portal("door"),
            );
    }
    Ok(builder.build()?)
}
