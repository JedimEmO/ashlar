//! The hab's service rooms: the galley's counters, dispenser, oven, cold
//! store and overhead lockers, the mess's tables and wall screen, the head's
//! wash unit, toilet, first-aid cabinet and towel rail, and the stores' tool
//! board.
//!
//! Each piece is authored in its wall's frame, centred on `X`: the wall face
//! at `Z = 0`, the room towards `+Z` and `Y` up from the deck. A mess table
//! stands free and is authored about its own middle. What stands on the
//! floor collides as its bounds, so the furnisher and the walk check see it.
//! Fronts are painted blue and worked surfaces are the desk's chipped
//! composite, so a galley does not read as one grey box.

use ashlar::glam::DQuat;
use ashlar::{
    Element, Geometry, MaterialDefinition, Part, Pose, Socket, SocketSurface, UvMode,
    ValidationError,
};
use ashlar_cloth::{Collider, CushionSpec, HangSpec, Hold, Weight, cushion};

use super::{bevelled, boxed, circle, rod_x, rod_z, rounded, solid};

/// A counter's worktop height and depth off its wall.
pub const COUNTER: [f64; 2] = [0.92, 0.64];
/// An overhead locker's foot, head and depth.
pub const LOCKER: [f64; 3] = [1.5, 2.2, 0.36];
/// A mess table's top height and width across.
pub const TABLE: [f64; 2] = [0.76, 0.8];
/// The dispenser: across, up and deep.
pub const DISPENSER: [f64; 3] = [0.46, 0.62, 0.34];
/// The oven stack: across, up and deep.
pub const OVEN: [f64; 3] = [0.7, 2.1, 0.64];
/// The cold store: across, up and deep.
pub const COLD_STORE: [f64; 3] = [1.1, 2.2, 0.72];
/// The wash unit's basin top height, width and depth.
pub const WASH: [f64; 3] = [0.84, 0.62, 0.46];
/// The towel rail's height.
pub const TOWEL_RAIL: f64 = 1.25;

/// Doors and drawers down a run `length` long, each about 0.6 m: the
/// `(min x, max x)` of each, a 4 mm gap between them.
fn units(length: f64) -> Vec<[f64; 2]> {
    let count = (length / 0.6).round().max(1.0);
    let width = length / count;
    let mut out = Vec::new();
    let mut x = -length * 0.5;
    while x < length * 0.5 - 1e-6 {
        out.push([x + 0.002, x + width - 0.002]);
        x += width;
    }
    out
}

/// A counter `length` long against its wall: a carcass on a dark toe kick,
/// a door and a drawer every 0.6 m with a bar pull each, a worktop with an
/// upstand, and a sink `sink` along `X` with a mixer tap. Things stand on its
/// `top`, the run beside the sink.
///
/// # Errors
///
/// What the part refuses.
pub fn counter(id: &str, length: f64, sink: Option<f64>) -> Result<Part, ValidationError> {
    let (x0, x1) = (-length * 0.5, length * 0.5);
    let [top, depth] = COUNTER;
    let face = depth - 0.04;
    let basin = sink.map(|s| boxed([s - 0.25, 0.7, 0.12], [s + 0.25, top + 0.05, 0.5]));
    let mut carcass = boxed([x0, 0.1, 0.0], [x1, top - 0.04, face - 0.02]);
    let mut worktop = Geometry::union_all([
        bevelled([x0, top - 0.04, 0.0], [x1, top, depth], 0.006),
        bevelled([x0, top - 0.01, 0.0], [x1, top + 0.11, 0.018], 0.004),
    ]);
    if let Some(cut) = &basin {
        carcass = carcass.subtract(cut.clone().cut_material("dark"));
        worktop = worktop.subtract(cut.clone().cut_material("rib"));
    }
    let mut fronts = Vec::new();
    let mut pulls = Vec::new();
    for [a, b] in units(length) {
        fronts.push(bevelled([a, 0.12, face - 0.02], [b, 0.66, face], 0.003));
        fronts.push(bevelled(
            [a, 0.67, face - 0.02],
            [b, top - 0.05, face],
            0.003,
        ));
        let mid = f64::midpoint(a, b);
        // A bar pull across the drawer, and one up the door by its edge.
        pulls.push(rod_x(0.008, mid - 0.12, mid + 0.12, 0.8, face + 0.025, 10));
        for x in [mid - 0.1, mid + 0.1] {
            pulls.push(rod_z(0.005, face, face + 0.025, x, 0.8, 8));
        }
        for y in [0.5, 0.6] {
            pulls.push(rod_z(0.005, face, face + 0.025, b - 0.06, y, 8));
        }
        pulls.push(Geometry::sweep(
            circle(0.008, 8),
            [
                [b - 0.06, 0.48, face + 0.025],
                [b - 0.06, 0.62, face + 0.025],
            ],
        ));
    }
    let mut part = Part::builder(id)
        .element(solid("carcass", carcass, "door").interior())
        .element(
            Element::new(
                "kick",
                boxed([x0, 0.0, 0.0], [x1, 0.1, face - 0.08]),
                "dark",
            )
            .interior(),
        )
        .element(
            Element::new("fronts", Geometry::union_all(fronts), "pipe-blue")
                .uv(UvMode::Box)
                .interior(),
        )
        .element(Element::new("pulls", Geometry::union_all(pulls), "rib").interior())
        .element(solid("worktop", worktop, "desk").uv(UvMode::Box).interior());
    let mut free = [x0 + 0.04, x1 - 0.04];
    if let Some(s) = sink {
        // The basin's steel and its drain, and a swan-neck tap off the upstand.
        let bowl = boxed([s - 0.25, 0.69, 0.12], [s + 0.25, 0.7, 0.5]);
        let drain = Geometry::cylinder(0.035, 0.006, 16).placed(Pose::at([s, 0.7, 0.31]));
        let tap = Geometry::union_all([
            rod_z(0.022, 0.018, 0.06, s, top + 0.06, 16),
            Geometry::sweep(
                circle(0.011, 10),
                [
                    [s, top + 0.06, 0.06],
                    [s, top + 0.28, 0.08],
                    [s, top + 0.3, 0.16],
                    [s, top + 0.22, 0.24],
                ],
            ),
            rod_x(0.006, s + 0.03, s + 0.1, top + 0.06, 0.05, 8),
        ]);
        part = part
            .element(Element::new("basin", bowl, "rib").interior())
            .element(Element::new("drain", drain, "dark").interior())
            .element(Element::new("tap", tap, "rib").interior());
        free = if s - x0 >= x1 - s {
            [x0 + 0.04, s - 0.3]
        } else {
            [s + 0.3, x1 - 0.04]
        };
    }
    part.socket(Socket::surface(
        "top",
        Pose::at([f64::midpoint(free[0], free[1]), top, depth * 0.5 + 0.02]),
        SocketSurface::new([free[1] - free[0], depth - 0.12]).clear(0.5),
    ))
    .build()
}

/// A hot drinks and ration dispenser standing on a counter, its foot at the
/// part origin: a hull-plate body, a dark bay with a nozzle over a drip
/// grating, a lit screen, two buttons and a green ready lamp.
///
/// # Errors
///
/// What the part refuses.
pub fn dispenser(id: &str) -> Result<Part, ValidationError> {
    let [w, h, d] = DISPENSER;
    let x = w * 0.5;
    let body = rounded([-x, 0.0, 0.0], [x, h, d], 0.03)
        .subtract(boxed([-0.15, 0.06, d - 0.16], [0.15, 0.34, d + 0.01]).cut_material("dark"));
    Part::builder(id)
        .element(
            Element::new("body", body, "hull")
                .uv(UvMode::Box)
                .interior(),
        )
        .element(
            Element::new(
                "nozzle",
                Geometry::union_all([
                    boxed([-0.05, 0.3, d - 0.16], [0.05, 0.34, d - 0.06]),
                    Geometry::cylinder(0.014, 0.05, 12).placed(Pose::at([0.0, 0.25, d - 0.1])),
                ]),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "drip",
                boxed([-0.14, 0.06, d - 0.15], [0.14, 0.075, d - 0.005]),
                "grating",
            )
            .interior(),
        )
        .element(
            Element::new(
                "screen-frame",
                bevelled([-0.17, 0.4, d - 0.005], [0.06, 0.56, d + 0.012], 0.004),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "screen",
                boxed([-0.155, 0.415, d + 0.012], [0.045, 0.545, d + 0.016]),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "buttons",
                Geometry::union_all([
                    rod_z(0.018, d, d + 0.014, 0.13, 0.5, 14),
                    rod_z(0.018, d, d + 0.014, 0.13, 0.43, 14),
                ]),
                "valve",
            )
            .interior(),
        )
        .element(
            Element::new(
                "lamp",
                rod_z(0.008, d, d + 0.01, 0.13, 0.57, 10),
                "lamp-green",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// A recess `lo` to `hi` in the face of a body at `z`, `depth` deep, for a
/// door's shadow line or a handle's pocket.
fn pocket(lo: [f64; 2], hi: [f64; 2], z: f64, depth: f64) -> Geometry {
    boxed([lo[0], lo[1], z - depth], [hi[0], hi[1], z + 0.01])
}

/// The oven stack: a tall hull-plate unit on a dark kick with a ration oven
/// at hand height, its door glazed onto a dark cavity, a warming drawer under
/// it, a heater compartment over it and a control strip with a screen.
///
/// # Errors
///
/// What the part refuses.
pub fn oven(id: &str) -> Result<Part, ValidationError> {
    let [w, h, d] = OVEN;
    let x = w * 0.5;
    let face = d - 0.03;
    let shadow = |y: f64| pocket([-x + 0.02, y - 0.004], [x - 0.02, y + 0.004], face, 0.01);
    let body = rounded([-x, 0.1, 0.0], [x, h, face], 0.01).subtract(
        Geometry::union_all([shadow(0.45), shadow(1.25), shadow(1.38)]).cut_material("dark"),
    );
    let door = bevelled([-x + 0.03, 0.5, face], [x - 0.03, 1.2, d], 0.006).subtract(
        boxed([-x + 0.1, 0.68, d - 0.012], [x - 0.1, 1.08, d + 0.01]).cut_material("dark"),
    );
    let pane = boxed([-x + 0.1, 0.68, d - 0.006], [x - 0.1, 1.08, d - 0.002]);
    let handles = Geometry::union_all([
        rod_x(0.011, -x + 0.08, x - 0.08, 1.15, d + 0.035, 12),
        rod_z(0.007, d, d + 0.035, -x + 0.1, 1.15, 8),
        rod_z(0.007, d, d + 0.035, x - 0.1, 1.15, 8),
        rod_x(0.011, -0.15, 0.15, 0.4, d + 0.03, 12),
        rod_z(0.007, face, d + 0.03, -0.13, 0.4, 8),
        rod_z(0.007, face, d + 0.03, 0.13, 0.4, 8),
    ]);
    let upper = bevelled([-x + 0.03, 1.42, face], [x - 0.03, 2.0, d], 0.006);
    Part::builder(id)
        .element(solid("body", body, "hull").uv(UvMode::Box).interior())
        .element(
            Element::new("kick", boxed([-x, 0.0, 0.0], [x, 0.1, face - 0.06]), "dark").interior(),
        )
        .element(
            Element::new(
                "fronts",
                Geometry::union_all([
                    door,
                    upper,
                    bevelled([-x + 0.03, 0.13, face], [x - 0.03, 0.44, d], 0.006),
                ]),
                "door",
            )
            .uv(UvMode::Box)
            .interior(),
        )
        .element(
            Element::new("window", pane, "glass")
                .interior()
                .standalone(),
        )
        .element(Element::new("handles", handles, "rib").interior())
        .element(
            Element::new(
                "controls",
                bevelled([-x + 0.03, 1.27, face], [x - 0.03, 1.37, d - 0.01], 0.004),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "readout",
                boxed([-x + 0.06, 1.29, d - 0.01], [0.05, 1.35, d - 0.006]),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "lamp",
                rod_z(0.009, d - 0.01, d, x - 0.1, 1.32, 10),
                "lamp-red",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// The cold store: a tall hull-plate cabinet with two doors on dark gasket
/// lines, long bar handles, a vent grating at its foot, a readout and a
/// green lamp.
///
/// # Errors
///
/// What the part refuses.
pub fn cold_store(id: &str) -> Result<Part, ValidationError> {
    let [w, h, d] = COLD_STORE;
    let x = w * 0.5;
    let face = d - 0.04;
    let body = rounded([-x, 0.0, 0.0], [x, h, face], 0.015).subtract(
        boxed(
            [-x + 0.06, 0.03, face - 0.03],
            [x - 0.06, 0.15, face + 0.01],
        )
        .cut_material("dark"),
    );
    let doors = Geometry::union_all([
        bevelled([-x + 0.02, 0.18, face], [-0.004, h - 0.03, d], 0.008),
        bevelled([0.004, 0.18, face], [x - 0.02, h - 0.03, d], 0.008),
    ]);
    let handles = Geometry::union_all([
        rod_z(0.009, d, d + 0.045, -0.05, 0.95, 10),
        rod_z(0.009, d, d + 0.045, -0.05, 1.55, 10),
        rod_z(0.009, d, d + 0.045, 0.05, 0.95, 10),
        rod_z(0.009, d, d + 0.045, 0.05, 1.55, 10),
        Geometry::sweep(
            circle(0.014, 12),
            [[-0.05, 0.92, d + 0.045], [-0.05, 1.58, d + 0.045]],
        ),
        Geometry::sweep(
            circle(0.014, 12),
            [[0.05, 0.92, d + 0.045], [0.05, 1.58, d + 0.045]],
        ),
    ]);
    Part::builder(id)
        .element(solid("body", body, "hull").uv(UvMode::Box).interior())
        .element(
            Element::new("doors", doors, "door")
                .uv(UvMode::Box)
                .interior(),
        )
        .element(Element::new("handles", handles, "rib").interior())
        .element(
            Element::new(
                "vent",
                boxed(
                    [-x + 0.07, 0.04, face - 0.02],
                    [x - 0.07, 0.14, face - 0.008],
                ),
                "grating",
            )
            .interior(),
        )
        .element(
            Element::new(
                "readout",
                boxed([-x + 0.12, 1.7, d], [-x + 0.36, 1.8, d + 0.006]),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "lamp",
                rod_z(0.01, d, d + 0.01, -x + 0.42, 1.75, 10),
                "lamp-green",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// Overhead lockers `length` long on a wall from [`LOCKER`]'s foot to its
/// head: a painted carcass with a lip under it, blue doors with a recessed
/// pull each and a latch at each door's foot.
///
/// # Errors
///
/// What the part refuses.
pub fn lockers(id: &str, length: f64) -> Result<Part, ValidationError> {
    let (x0, x1) = (-length * 0.5, length * 0.5);
    let [foot, head, depth] = LOCKER;
    let face = depth - 0.02;
    let mut fronts = Vec::new();
    let mut latches = Vec::new();
    for [a, b] in units(length) {
        fronts.push(
            bevelled([a, foot + 0.04, face], [b, head - 0.03, depth], 0.004).subtract(pocket(
                [b - 0.12, foot + 0.07],
                [b - 0.04, foot + 0.11],
                depth,
                0.012,
            )),
        );
        latches.push(bevelled(
            [b - 0.11, foot + 0.075, depth - 0.006],
            [b - 0.05, foot + 0.09, depth + 0.004],
            0.002,
        ));
    }
    Part::builder(id)
        .element(
            Element::new(
                "carcass",
                Geometry::union_all([
                    boxed([x0, foot, 0.0], [x1, head, face]),
                    boxed([x0, foot - 0.02, 0.0], [x1, foot + 0.005, depth + 0.01]),
                ]),
                "tray",
            )
            .uv(UvMode::Box)
            .interior(),
        )
        .element(
            Element::new("fronts", Geometry::union_all(fronts), "pipe-blue")
                .uv(UvMode::Box)
                .interior(),
        )
        .element(Element::new("latches", Geometry::union_all(latches), "rib").interior())
        .build()
}

/// A mess table `length` along `X` and [`TABLE`] across, about the part
/// origin on the deck: a chipped top on an edge band, two pedestals on foot
/// plates bolted down and a rail between them. Things stand on its `top`.
///
/// # Errors
///
/// What the part refuses.
pub fn table(id: &str, length: f64) -> Result<Part, ValidationError> {
    let [top, across] = TABLE;
    let (x, z) = (length * 0.5, across * 0.5);
    let mut legs = Vec::new();
    let mut plates = Vec::new();
    for px in [-x + 0.35, x - 0.35] {
        legs.push(bevelled(
            [px - 0.05, 0.03, -0.05],
            [px + 0.05, top - 0.05, 0.05],
            0.01,
        ));
        plates.push(bevelled(
            [px - 0.18, 0.0, -0.22],
            [px + 0.18, 0.03, 0.22],
            0.008,
        ));
        for (bx, bz) in [(-0.14, -0.18), (0.14, -0.18), (-0.14, 0.18), (0.14, 0.18)] {
            plates.push(Geometry::cylinder(0.012, 0.012, 8).placed(Pose::at([px + bx, 0.03, bz])));
        }
    }
    legs.push(boxed([-x + 0.35, 0.18, -0.03], [x - 0.35, 0.24, 0.03]));
    legs.push(boxed(
        [-x + 0.12, top - 0.09, -0.03],
        [x - 0.12, top - 0.05, 0.03],
    ));
    Part::builder(id)
        .element(
            solid(
                "top",
                bevelled([-x, top - 0.035, -z], [x, top, z], 0.008),
                "desk",
            )
            .uv(UvMode::Box)
            .interior(),
        )
        .element(
            Element::new(
                "band",
                bevelled(
                    [-x + 0.01, top - 0.05, -z + 0.01],
                    [x - 0.01, top - 0.03, z - 0.01],
                    0.004,
                ),
                "rib",
            )
            .interior(),
        )
        .element(solid("legs", Geometry::union_all(legs), "rib").interior())
        .element(Element::new("plates", Geometry::union_all(plates), "tray").interior())
        .socket(Socket::surface(
            "top",
            Pose::at([0.0, top, 0.0]),
            SocketSurface::new([length - 0.12, across - 0.1]).clear(0.5),
        ))
        .build()
}

/// A wall screen `size` across and up, its foot at the part origin: a deep
/// dark frame and the lit face, which shows the planet feed.
///
/// # Errors
///
/// What the part refuses.
pub fn wall_screen(id: &str, size: [f64; 2]) -> Result<Part, ValidationError> {
    let [w, h] = size;
    let x = w * 0.5;
    Part::builder(id)
        .element(
            Element::new(
                "frame",
                bevelled([-x, 0.0, 0.0], [x, h, 0.05], 0.01)
                    .subtract(boxed([-x + 0.04, 0.04, 0.04], [x - 0.04, h - 0.04, 0.06])),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "face",
                boxed([-x + 0.04, 0.04, 0.038], [x - 0.04, h - 0.04, 0.042]),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "brackets",
                Geometry::union_all([
                    boxed([-x + 0.1, h * 0.3, 0.0], [-x + 0.14, h * 0.7, 0.012]),
                    boxed([x - 0.14, h * 0.3, 0.0], [x - 0.1, h * 0.7, 0.012]),
                ]),
                "tray",
            )
            .interior(),
        )
        .build()
}

/// The head's wash unit: a wall-hung cabinet under a basin top with its
/// bowl and tap, a mirror over it and a ledge under the mirror. The mirror is
/// glass over a dark backing, so it shows the room's light and not the wall.
/// Things stand on its `ledge`.
///
/// # Errors
///
/// What the part refuses.
pub fn wash_unit(id: &str) -> Result<Part, ValidationError> {
    let [top, w, d] = WASH;
    let x = w * 0.5;
    let bowl = boxed([-0.2, top - 0.14, 0.1], [0.2, top + 0.05, d - 0.06]);
    let cabinet = boxed([-x + 0.01, 0.32, 0.0], [x - 0.01, top - 0.04, d - 0.04])
        .subtract(bowl.clone().cut_material("dark"));
    let basin =
        bevelled([-x, top - 0.04, 0.0], [x, top, d], 0.01).subtract(bowl.cut_material("hull"));
    let tap = Geometry::union_all([
        Geometry::cylinder(0.02, 0.05, 14).placed(Pose::at([0.0, top, 0.05])),
        Geometry::sweep(
            circle(0.01, 10),
            [
                [0.0, top + 0.04, 0.05],
                [0.0, top + 0.11, 0.07],
                [0.0, top + 0.09, 0.16],
            ],
        ),
    ]);
    Part::builder(id)
        .element(solid("cabinet", cabinet, "door").uv(UvMode::Box).interior())
        .element(
            Element::new(
                "front",
                bevelled(
                    [-x + 0.01, 0.33, d - 0.04],
                    [x - 0.01, top - 0.05, d - 0.02],
                    0.004,
                )
                .subtract(pocket(
                    [-0.08, top - 0.12],
                    [0.08, top - 0.08],
                    d - 0.02,
                    0.012,
                )),
                "pipe-blue",
            )
            .uv(UvMode::Box)
            .interior(),
        )
        .element(solid("basin", basin, "hull").uv(UvMode::Box).interior())
        .element(
            Element::new(
                "drain",
                Geometry::cylinder(0.025, 0.004, 14).placed(Pose::at([
                    0.0,
                    top - 0.14,
                    d * 0.5 + 0.02,
                ])),
                "rib",
            )
            .interior(),
        )
        .element(Element::new("tap", tap, "rib").interior())
        .element(
            Element::new(
                "ledge",
                bevelled([-x + 0.04, 1.08, 0.0], [x - 0.04, 1.1, 0.12], 0.003),
                "tray",
            )
            .interior(),
        )
        .element(
            Element::new(
                "mirror-back",
                bevelled([-x + 0.02, 1.12, 0.0], [x - 0.02, 1.86, 0.025], 0.006),
                "dark",
            )
            .interior(),
        )
        .element(
            Element::new(
                "mirror",
                boxed([-x + 0.04, 1.14, 0.025], [x - 0.04, 1.84, 0.03]),
                "glass",
            )
            .interior()
            .standalone(),
        )
        .socket(Socket::surface(
            "ledge",
            Pose::at([0.0, 1.1, 0.06]),
            SocketSurface::new([w - 0.12, 0.1]).clear(0.03),
        ))
        .build()
}

/// The head's toilet: a cistern box on the wall with a flush plate, and a
/// wall-hung pan with its seat and lid down.
///
/// # Errors
///
/// What the part refuses.
pub fn toilet(id: &str) -> Result<Part, ValidationError> {
    let pan = Geometry::union_all([
        rounded([-0.18, 0.28, 0.18], [0.18, 0.4, 0.66], 0.05),
        rounded([-0.12, 0.2, 0.2], [0.12, 0.32, 0.5], 0.04),
    ]);
    let seat = bevelled([-0.185, 0.4, 0.2], [0.185, 0.43, 0.67], 0.01);
    Part::builder(id)
        .element(
            solid(
                "cistern",
                bevelled([-0.25, 0.0, 0.0], [0.25, 1.05, 0.2], 0.012),
                "door",
            )
            .uv(UvMode::Box)
            .interior(),
        )
        .element(
            Element::new(
                "flush",
                Geometry::union_all([
                    bevelled([-0.1, 0.82, 0.2], [0.1, 0.94, 0.208], 0.003),
                    rod_z(0.03, 0.2, 0.214, -0.045, 0.88, 14),
                    rod_z(0.03, 0.2, 0.214, 0.045, 0.88, 14),
                ]),
                "rib",
            )
            .interior(),
        )
        .element(solid("pan", pan, "hull").uv(UvMode::Box).interior())
        .element(
            Element::new("seat", seat, "seal")
                .uv(UvMode::Box)
                .interior(),
        )
        .build()
}

/// The first-aid cabinet, the medbay's stand-in: a wall box with a red cross
/// on its door, a latch and a green lamp, its foot at 1.25 m.
///
/// # Errors
///
/// What the part refuses.
pub fn first_aid(id: &str) -> Result<Part, ValidationError> {
    let (x, y0, y1, d) = (0.24, 1.25, 1.85, 0.18);
    Part::builder(id)
        .element(
            Element::new(
                "box",
                bevelled([-x, y0, 0.0], [x, y1, d - 0.02], 0.01),
                "hull",
            )
            .uv(UvMode::Box)
            .interior(),
        )
        .element(
            Element::new(
                "door",
                bevelled(
                    [-x + 0.015, y0 + 0.015, d - 0.02],
                    [x - 0.015, y1 - 0.015, d],
                    0.004,
                ),
                "panel-cabin",
            )
            .uv(UvMode::Box)
            .interior(),
        )
        .element(
            Element::new(
                "cross",
                Geometry::union_all([
                    boxed([-0.035, 1.43, d], [0.035, 1.67, d + 0.004]),
                    boxed([-0.12, 1.515, d], [0.12, 1.585, d + 0.004]),
                ]),
                "valve",
            )
            .interior(),
        )
        .element(
            Element::new(
                "latch",
                bevelled([x - 0.07, 1.5, d], [x - 0.035, 1.6, d + 0.015], 0.003),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "lamp",
                rod_z(0.008, d, d + 0.008, 0.0, y1 - 0.06, 10),
                "lamp-green",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// A towel hung from a rail between `from` and `to` at `y`, `z` off the
/// wall: a heavy cloth gathered a little on the rail and falling against
/// the wall.
fn towel(from: f64, to: f64, y: f64, z: f64, seed: u64) -> Result<Geometry, ValidationError> {
    let key = format!("station:towel|{from:.3}|{to:.3}|{y:.3}|{z:.3}|{seed}");
    let draped = crate::things::shapes::memo(&key, || {
        ashlar_cloth::hang(&HangSpec {
            size: [(to - from) / 0.9, 0.46],
            spacing: 0.03,
            thickness: 0.006,
            weight: Weight::Wool,
            hold: Hold::Rod {
                from: [from, y + 0.018, z],
                to: [to, y + 0.018, z],
                gather: 0.9,
            },
            behind: Some([[0.0, 0.0, 0.012], [0.0, 0.0, 1.0]]),
            colliders: vec![Collider::Plane {
                point: [0.0, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
            }],
            rumple: None,
            seed,
        })
    })?;
    Ok(draped.geometry())
}

/// A folded towel lying on a shelf, `size` in plan, its foot at `y = 0`.
fn folded(size: [f64; 2], height: f64, seed: u64) -> Result<Geometry, ValidationError> {
    let (geometry, _) = cushion(&CushionSpec {
        size,
        corner: 0.015,
        height,
        edge: height * 0.85,
        fullness: 0.85,
        pinch: 0.0,
        resolution: 0.02,
        wrinkle: 0.0015,
        seed,
        ..CushionSpec::default()
    })?;
    Ok(geometry)
}

/// The head's towel rail: a bar on two brackets with two towels hung from
/// it, and a shelf over it with a stack of folded ones.
///
/// # Errors
///
/// What the part refuses.
pub fn towel_rail(id: &str) -> Result<Part, ValidationError> {
    let y = TOWEL_RAIL;
    let z = 0.07;
    let shelf = y + 0.45;
    let mut stack = Vec::new();
    let mut lift = shelf;
    for ((size, off), k) in [([0.34, 0.2], 0.0), ([0.33, 0.19], 1.0), ([0.3, 0.18], 2.0)]
        .into_iter()
        .zip(0_u64..)
    {
        stack.push(
            folded(size, 0.045, k)?.placed(
                Pose::at([0.02 * off - 0.1, lift, 0.12])
                    .rotated(DQuat::from_rotation_y(0.04 * off - 0.03)),
            ),
        );
        lift += 0.045;
    }
    Part::builder(id)
        .element(
            Element::new(
                "rail",
                Geometry::union_all([
                    rod_x(0.012, -0.34, 0.34, y, z, 14),
                    rod_z(0.01, 0.0, z, -0.32, y, 10),
                    rod_z(0.01, 0.0, z, 0.32, y, 10),
                    rod_z(0.03, 0.0, 0.008, -0.32, y, 14),
                    rod_z(0.03, 0.0, 0.008, 0.32, y, 14),
                ]),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "towels",
                Geometry::union_all([towel(-0.3, -0.02, y, z, 1)?, towel(0.02, 0.28, y, z, 2)?]),
                "cushion",
            )
            .uv(UvMode::Intrinsic)
            .interior(),
        )
        .element(
            Element::new(
                "shelf",
                Geometry::union_all([
                    bevelled([-0.3, shelf - 0.02, 0.0], [0.3, shelf, 0.24], 0.004),
                    boxed([-0.26, shelf - 0.16, 0.0], [-0.24, shelf - 0.02, 0.012]),
                    boxed([0.24, shelf - 0.16, 0.0], [0.26, shelf - 0.02, 0.012]),
                ]),
                "tray",
            )
            .interior(),
        )
        .element(
            Element::new("folded", Geometry::union_all(stack), "cushion")
                .uv(UvMode::Intrinsic)
                .interior(),
        )
        .build()
}

/// The stores' tool board `length` long, its foot at 1.0 m: a painted board
/// on battens, a rail of hooks along it, and the outlines of the tools that
/// belong there with the tools hung in most of them.
///
/// # Errors
///
/// What the part refuses.
pub fn tool_board(id: &str, length: f64) -> Result<Part, ValidationError> {
    let (x0, x1) = (-length * 0.5, length * 0.5);
    let (y0, y1) = (1.0, 1.9);
    let board = bevelled([x0, y0, 0.02], [x1, y1, 0.035], 0.004);
    let battens = Geometry::union_all([
        boxed([x0 + 0.05, y0 + 0.05, 0.0], [x1 - 0.05, y0 + 0.1, 0.02]),
        boxed([x0 + 0.05, y1 - 0.1, 0.0], [x1 - 0.05, y1 - 0.05, 0.02]),
    ]);
    let mut hooks = Vec::new();
    let mut steel = Vec::new();
    let mut grips = Vec::new();
    let mut outlines = Vec::new();
    let count = ((length - 0.2) / 0.22).floor().max(1.0);
    let step = (length - 0.2) / count;
    let mut x = x0 + 0.1 + step * 0.5;
    let mut k = 0_u32;
    while x < x1 - 0.1 {
        let top = 1.72;
        hooks.push(rod_z(0.006, 0.035, 0.09, x, top, 8));
        // The outline painted where the tool hangs.
        outlines.push(boxed(
            [x - 0.035, top - 0.42, 0.035],
            [x + 0.035, top - 0.02, 0.037],
        ));
        if k % 4 != 3 {
            match k % 3 {
                // A spanner: a flat bar with a jaw at each end.
                0 => {
                    steel.push(boxed(
                        [x - 0.012, top - 0.34, 0.05],
                        [x + 0.012, top - 0.04, 0.058],
                    ));
                    steel.push(rod_z(0.028, 0.05, 0.058, x, top - 0.36, 12));
                    steel.push(rod_z(0.022, 0.05, 0.058, x, top - 0.03, 12));
                }
                // A driver: a shaft under a grip.
                1 => {
                    steel.push(Geometry::sweep(
                        circle(0.004, 8),
                        [[x, top - 0.4, 0.06], [x, top - 0.18, 0.06]],
                    ));
                    grips.push(rounded(
                        [x - 0.016, top - 0.18, 0.044],
                        [x + 0.016, top - 0.04, 0.076],
                        0.01,
                    ));
                }
                // A hammer: a head across a handle.
                _ => {
                    grips.push(rounded(
                        [x - 0.014, top - 0.38, 0.046],
                        [x + 0.014, top - 0.1, 0.074],
                        0.008,
                    ));
                    steel.push(bevelled(
                        [x - 0.06, top - 0.1, 0.04],
                        [x + 0.06, top - 0.05, 0.08],
                        0.006,
                    ));
                }
            }
        }
        x += step;
        k += 1;
    }
    let mut part = Part::builder(id)
        .element(
            Element::new("board", board, "tray")
                .uv(UvMode::Box)
                .interior(),
        )
        .element(Element::new("battens", battens, "rib").interior())
        .element(Element::new("hooks", Geometry::union_all(hooks), "rib").interior())
        .element(Element::new("outlines", Geometry::union_all(outlines), "band").interior());
    if !steel.is_empty() {
        part = part.element(Element::new("tools", Geometry::union_all(steel), "rib").interior());
    }
    if !grips.is_empty() {
        part = part.element(Element::new("grips", Geometry::union_all(grips), "valve").interior());
    }
    part.build()
}

/// One of each piece at the hab's sizes.
///
/// # Errors
///
/// The first that does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        counter("station:counter", 3.0, Some(0.9))?,
        counter("station:counter-plain", 1.8, None)?,
        dispenser("station:dispenser")?,
        oven("station:oven")?,
        cold_store("station:cold-store")?,
        lockers("station:lockers", 2.4)?,
        table("station:mess-table", 1.8)?,
        wall_screen("station:wall-screen", [1.2, 0.7])?,
        wash_unit("station:wash-unit")?,
        toilet("station:toilet")?,
        first_aid("station:first-aid")?,
        towel_rail("station:towel-rail")?,
        tool_board("station:tool-board", 1.6)?,
    ])
}

/// The service rooms bind only the kit's slots, so they add no definitions.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    Vec::new()
}
