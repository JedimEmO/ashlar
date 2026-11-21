//! The game's own parts: an adobe cottage and a lamp post, and the green
//! that places the cottage beside its lamp.
//!
//! Everything else the settlement places comes from a kit crate or from the
//! generator. These two stay here to show a game authoring parts of its own,
//! by hand, beside them. The cottage is the worked example of a building you
//! can walk into: walls that are separate elements so each has a collider of
//! its own, a door leaf on a hinge, windows that are portals with glass you
//! can see through, and a room with its furniture placed by hand.
use std::f64::consts::PI;

use anyhow::Result;
use ashlar::furnish::{Catalogue, FurnishRoom, RoomKind};
use ashlar::{
    Axis, Binding, Building, Collision, Element, Geometry, Instance, Joint, ParamValue, Part, Pose,
    Room, StandIn, glam::DQuat,
};
use ashlar_showcase::household::Household;

/// Where the green's cottage stands in the green's frame, its lamp at the
/// origin: `x`, `z`, the turn about `+Y` and the adobe colour.
pub const COTTAGE: (f64, f64, f64, [f32; 3]) = (4.0, 4.0, -0.3, [0.30, 0.27, 0.24]);

/// The middle of a cottage's door along its front, in the cottage's frame:
/// the front is the `z = 0` face and the door opens through it toward `-Z`.
pub const DOOR: [f64; 2] = [3.0, 0.0];

/// The cottage's room, as the building declares it.
pub const ROOM: &str = "cottage/room";

/// The cottage's outside: 6 m along its front, 5 m deep, walls 3 m tall and
/// 0.3 m thick, and a floor 0.2 m over the ground.
const SIZE: [f64; 3] = [6.0, 3.0, 5.0];
/// See [`SIZE`].
const WALL: f64 = 0.3;
/// See [`SIZE`].
const FLOOR: f64 = 0.2;
/// How far round an opening its collar reaches: the wall that carries the
/// opening's portal and no collider.
const COLLAR: f64 = 0.05;

/// One opening in the front wall: `x` from and to, `y` from and to, and the
/// portal its cutter carries.
struct Opening {
    id: &'static str,
    x: [f64; 2],
    y: [f64; 2],
}

/// The front's two windows and its door, west to east.
const OPENINGS: [Opening; 3] = [
    Opening {
        id: "window-west",
        x: [0.8, 2.0],
        y: [1.1, 2.3],
    },
    Opening {
        id: "door",
        x: [2.5, 3.5],
        y: [FLOOR, 2.3],
    },
    Opening {
        id: "window-east",
        x: [4.0, 5.2],
        y: [1.1, 2.3],
    },
];

/// A box from `min` to `max`.
fn boxed(min: [f64; 3], max: [f64; 3]) -> Geometry {
    Geometry::cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]]).placed(Pose::at(min))
}

/// A piece of the front wall, from `x0` to `x1` and `y0` to `y1`, with a
/// collider of its own.
fn front(id: String, x: [f64; 2], y: [f64; 2]) -> Element {
    Element::new(id, boxed([x[0], y[0], 0.0], [x[1], y[1], WALL]), "wall")
        .collision(Collision::Bounds)
        .far()
}

/// The cottage: adobe walls with a door and two windows, a chimney, sills, a
/// floor, a pitched roof of clay tiles, a boarded door on a hinge, and two
/// barred windows of clear glass.
///
/// Each wall is its own element with its own [`Collision::Bounds`], because a
/// proxy is per element and the box round one hollow element would be solid
/// across the doorway. The back and side walls are one box each. The front is
/// cut into piers, sill walls, a threshold under the door and lintels round
/// the openings, each a box, and a thin collar round each opening that carries
/// its cutter. The cutter is a
/// portal (`window-west`, `door`, `window-east`), so the room behind it is
/// reached through it, and the collar has no collider, so the doorway is
/// open. Every piece of the front is [`far`](Element::far), so a coarse level
/// does not drop a narrow pier and open the wall.
///
/// The door's leaf hangs on the joint `door`, which closes the door's portal
/// while it is shut. From level 1, where the room's floor and furniture are
/// gone, a shut leaf stands in for it. Each window has a frame with one bar
/// each way, clear glass in slot `glass`, and from level 1 a far pane in slot
/// `glass_far`, so a distant window shows a lit room rather than a hole into
/// an empty shell. The glass has a collider: a jump onto the sill wall must
/// not carry the walker through a window.
///
/// The part is collated: each placement cooks to one piece per material slot,
/// cut and side instead of one per element. The glass and the leaf are
/// standalone, so a game can still find them.
///
/// # Errors
///
/// The part does not validate.
#[allow(
    clippy::too_many_lines,
    reason = "the worked example reads top to bottom, wall by wall, as its doc walks it"
)]
pub fn cottage() -> Result<Part> {
    let [width, height, depth] = SIZE;
    let mut part = Part::builder("village:cottage")
        .element(
            Element::new(
                "wall-back",
                boxed([0.0, 0.0, depth - WALL], [width, height, depth]),
                "wall",
            )
            .collision(Collision::Bounds)
            .far(),
        )
        .element(
            Element::new(
                "wall-west",
                boxed([0.0, 0.0, WALL], [WALL, height, depth - WALL]),
                "wall",
            )
            .collision(Collision::Bounds)
            .far(),
        )
        .element(
            Element::new(
                "wall-east",
                boxed([width - WALL, 0.0, WALL], [width, height, depth - WALL]),
                "wall",
            )
            .collision(Collision::Bounds)
            .far(),
        );

    // The front, west to east: a pier, then round each opening its sill wall,
    // collar and lintel, then the pier after it.
    let mut cursor = 0.0;
    for (index, opening) in OPENINGS.iter().enumerate() {
        let x = [opening.x[0] - COLLAR, opening.x[1] + COLLAR];
        part = part.element(front(
            format!("pier-{index}"),
            [cursor, x[0]],
            [0.0, height],
        ));
        cursor = x[1];
        // Under a window, a sill wall up to the collar. Under the door, the
        // threshold up to the floor, which the walker steps onto: the collar
        // starts at the floor and its cutter a little under it.
        let (bottom, cut_from) = if opening.y[0] > FLOOR {
            part = part.element(front(
                format!("sill-wall-{}", opening.id),
                x,
                [0.0, opening.y[0] - COLLAR],
            ));
            (opening.y[0] - COLLAR, opening.y[0])
        } else {
            part = part.element(front(format!("threshold-{}", opening.id), x, [0.0, FLOOR]));
            (FLOOR, FLOOR - 0.05)
        };
        let top = opening.y[1] + COLLAR;
        part = part.element(front(format!("lintel-{}", opening.id), x, [top, height]));
        let cutter = boxed(
            [opening.x[0], cut_from, -0.05],
            [opening.x[1], opening.y[1], WALL + 0.05],
        )
        .portal(opening.id);
        part = part.element(
            Element::new(
                format!("collar-{}", opening.id),
                boxed([x[0], bottom, 0.0], [x[1], top, WALL]).subtract(cutter),
                "wall",
            )
            .cut_material("trim")
            .far(),
        );
    }
    part = part.element(front("pier-3".into(), [cursor, width], [0.0, height]));

    for opening in OPENINGS.iter().filter(|opening| opening.id != "door") {
        part = window(part, opening);
    }
    part = door(part, &OPENINGS[1]);

    // A gable profile in X/Z-as-height, extruded along the cottage's depth.
    let roof = Geometry::extrude([[-0.4, 0.0], [6.4, 0.0], [3.0, 2.2]], 5.8).placed(
        // A quarter turn about X stands the profile up and runs it along -Z,
        // so it starts at the back eave and ends at the front one.
        Pose::at([0.0, height, 5.4]).rotated(DQuat::from_rotation_x(-PI / 2.0)),
    );
    Ok(part
        .element(
            Element::new(
                "floor",
                boxed([WALL, 0.0, WALL], [width - WALL, FLOOR, depth - WALL]),
                "floor",
            )
            .interior()
            .collision(Collision::Bounds),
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
        // Outside the face only: a sill reaching into the reveal would lie in
        // the plane of the reveal's floor.
        .element(Element::new(
            "sills",
            Geometry::union_all([
                boxed([0.7, 1.0, -0.2], [2.1, 1.1, 0.0]),
                boxed([3.9, 1.0, -0.2], [5.3, 1.1, 0.0]),
            ]),
            "trim",
        ))
        .collated()
        .build()?)
}

/// The middle of the wall's depth, where a window's glass stands.
const PANE: f64 = WALL * 0.5;

/// A window's frame, bars, clear glass and far pane in `opening`.
///
/// The frame is 5 cm wide and 6 cm deep and runs a centimetre into the
/// reveal on every side, so none of its faces lies in a reveal's plane. The
/// bars, one each way, are 25 mm across and go at level 1 with the clear
/// glass; the upright is 35 mm deep and the cross bar 32 mm, so where they
/// cross no face of one lies in a face of the other. The far pane stands in
/// from level 1 until the opening closes at its size.
fn window(part: ashlar::PartBuilder, opening: &Opening) -> ashlar::PartBuilder {
    let id = opening.id;
    let [x0, x1] = opening.x;
    let [y0, y1] = opening.y;
    let frame = boxed(
        [x0 - 0.01, y0 - 0.01, PANE - 0.03],
        [x1 + 0.01, y1 + 0.01, PANE + 0.03],
    )
    .subtract(boxed(
        [x0 + 0.05, y0 + 0.05, PANE - 0.05],
        [x1 - 0.05, y1 - 0.05, PANE + 0.05],
    ));
    let (mx, my) = (f64::midpoint(x0, x1), f64::midpoint(y0, y1));
    let bars = Geometry::union_all([
        boxed(
            [mx - 0.0125, y0 + 0.045, PANE - 0.0175],
            [mx + 0.0125, y1 - 0.045, PANE + 0.0175],
        ),
        boxed(
            [x0 + 0.045, my - 0.0125, PANE - 0.016],
            [x1 - 0.045, my + 0.0125, PANE + 0.016],
        ),
    ]);
    // Into the frame's rebate by a centimetre each side, 10 mm thick.
    let pane = || {
        boxed(
            [x0 + 0.04, y0 + 0.04, PANE - 0.005],
            [x1 - 0.04, y1 - 0.04, PANE + 0.005],
        )
    };
    let size = (x1 - x0).min(y1 - y0);
    part.element(
        Element::new(format!("frame-{id}"), frame, "frame")
            .collision(Collision::Bounds)
            .far(),
    )
    .element(Element::new(format!("bars-{id}"), bars, "frame").lod_size(0.0))
    .element(
        Element::new(format!("glass-{id}"), pane(), "glass")
            .standalone()
            .collision(Collision::Bounds)
            .lod_size(0.0),
    )
    .element(
        Element::new(format!("glass-far-{id}"), pane(), "glass_far")
            .standalone()
            .stand_in(StandIn::from_size(0.0))
            .lod_size(size),
    )
}

/// How far the door opens, radians: past square to the wall, which is 2 m
/// away beside its hinge.
const DOOR_OPEN: f64 = 1.6;

/// The boarded leaf in the door `opening`, its strap hinges, and the shut
/// leaf that stands in for it from level 1.
///
/// The leaf hangs on the west jamb at the room's face and swings into the
/// room. Five boards with V grooves on the outside, a backing, and three
/// ledges on the room side; 45 mm in all, its room side 20 mm inside the
/// room's face. A positive turn about `+Y` would carry its free edge out of
/// the cottage, so the open limit is negative.
fn door(part: ashlar::PartBuilder, opening: &Opening) -> ashlar::PartBuilder {
    let [x0, x1] = [opening.x[0] + 0.004, opening.x[1] - 0.004];
    let [y0, y1] = [opening.y[0] + 0.006, opening.y[1] - 0.004];
    let face = WALL - 0.02;
    let back = face - 0.045;
    let board = (x1 - x0) / 5.0;
    let mut pieces: Vec<Geometry> = (0..5)
        .map(|k| {
            let k = f64::from(k);
            boxed(
                [x0 + k * board + 0.0015, y0, back],
                [x0 + (k + 1.0) * board - 0.0015, y1, back + 0.012],
            )
        })
        .collect();
    pieces.push(boxed([x0, y0, back + 0.012], [x1, y1, face - 0.025]));
    for y in [y0 + 0.2, f64::midpoint(y0, y1) - 0.05, y1 - 0.3] {
        pieces.push(boxed(
            [x0 + 0.06, y, face - 0.025],
            [x1 - 0.06, y + 0.1, face],
        ));
    }
    let iron = Geometry::union_all(
        [y0 + 0.24, y1 - 0.26]
            .map(|y| boxed([x0 + 0.02, y, back - 0.005], [x0 + 0.62, y + 0.04, back])),
    );
    let hinge = [opening.x[0], 0.0, WALL];
    part.element(
        Element::new("leaf-door", Geometry::union_all(pieces), "door")
            .collision(Collision::Bounds)
            .lod_size(0.0)
            .on_joint("door"),
    )
    .element(
        Element::new("leaf-iron", iron, "metal")
            .lod_size(0.0)
            .on_joint("door"),
    )
    .element(
        Element::new(
            "shut-door",
            boxed(
                [opening.x[0], opening.y[0], PANE - 0.02],
                [opening.x[1], opening.y[1], PANE + 0.02],
            ),
            "door",
        )
        .stand_in(StandIn::from_size(0.0))
        .lod_size(opening.x[1] - opening.x[0]),
    )
    .joint(Joint::hinge("door", Pose::at(hinge), Axis::Y, [-DOOR_OPEN, 0.0]).closing("door"))
}

/// The cottage's room as furnishing sees it: a bedroom with a table, its
/// floor at the floor slab's top and its ceiling the underside of the roof.
fn room() -> FurnishRoom {
    FurnishRoom {
        id: ROOM.into(),
        kind: RoomKind::Bedroom,
        group: None,
        ring: Vec::new(),
        floor: FLOOR,
        height: SIZE[1] - FLOOR,
        openings: Vec::new(),
    }
}

/// The furniture, placed by hand in the cottage's frame: the household
/// catalogue's part, and where its origin (the middle of its back edge) goes
/// and which way its front faces.
///
/// The bed's head is against the back wall and the chest beside it; the
/// table set stands east of the door, clear of the door's swing and of the
/// way in; the pendant hangs in the middle of the room.
const FURNITURE: [(&str, [f64; 3], f64); 4] = [
    ("bed", [1.3, FLOOR, 4.68], PI),
    ("chest", [4.6, FLOOR, 4.68], PI),
    ("table-set", [4.25, FLOOR, 1.9], 0.0),
    (
        "pendant",
        [3.0, SIZE[1] - ashlar::furnish::LAMP_DROP, 2.5],
        0.0,
    ),
];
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

/// The green: the lamp, and the cottage beside it where [`COTTAGE`] says, in
/// its adobe colour, with its room and its furniture.
///
/// The room lists the door and both windows as its portals, so the culler
/// draws it from outside through any of them. Each piece of furniture is a
/// placement of its own, posed in the green's frame through the cottage's,
/// and zoned to the room by the catalogue, so it is hidden with the room.
///
/// # Errors
///
/// A part or the assembly does not validate.
pub fn village() -> Result<Building> {
    let (x, z, turn, colour) = COTTAGE;
    let place = Pose::at([x, 0.0, z]).rotated(DQuat::from_rotation_y(turn));
    let mut builder = Building::builder("village:green")
        .part(cottage()?)
        .part(lamp()?)
        .material("wall", "library:adobe")
        .material("trim", "library:formed-concrete")
        .material("floor", "library:wood-floor")
        .material("roof", "library:clay-roof-tiles")
        .material("glass", "library:window-glass")
        .material("glass_far", "showcase:house-glass-far")
        .material("frame", "showcase:dark-oak")
        .material("door", "showcase:paint-blue")
        .material("metal", "showcase:forged-iron")
        .material("light", "showcase:lamp-glow")
        .material("timber_frame", "showcase:dark-oak")
        .material("linen", "showcase:linen")
        .material("cloth", "showcase:rug-madder")
        .material("ceramic", "showcase:earthenware")
        .material("shade", "showcase:lamp-shade")
        .material("lamp", "showcase:lamp-glow")
        .instance(Instance::new("lamp", "village:lamp").placed(Pose::at([0.0, 0.0, 0.0])))
        // Earth colours in linear albedo, around the library's own 0.38,
        // 0.26, 0.15: a sunlit wall reads several times brighter than its
        // albedo. A binding with parameters is a material of its own; the
        // content step bakes one set per distinct colour.
        .instance(
            Instance::new("cottage", "village:cottage")
                .placed(place)
                .binding(
                    "wall",
                    Binding::new("library:adobe").param("color", ParamValue::Color(colour)),
                ),
        )
        .room(
            Room::new(
                ROOM,
                [SIZE[0] - 2.0 * WALL, SIZE[1] - FLOOR, SIZE[2] - 2.0 * WALL],
            )
            .placed(place.compose(Pose::at([WALL, FLOOR, WALL])))
            .portal("door")
            .portal("window-west")
            .portal("window-east"),
        );
    // The household's bed and chest are the showcase's things now, and wear
    // their own slots: oak, iron, ticking, linen and wool.
    for (slot, key) in ashlar_showcase::things::bindings() {
        if !matches!(slot, "metal" | "ceramic" | "lamp") {
            builder = builder.material(slot, key);
        }
    }
    let room = room();
    for (item, at, facing) in FURNITURE {
        let id = format!("cottage-{item}");
        builder = builder.part(Household.part(item, &id, &room)?).instance(
            Instance::new(&id, &id)
                .placed(place.compose(Pose::at(at).rotated(DQuat::from_rotation_y(facing)))),
        );
    }
    Ok(builder.build()?)
}
