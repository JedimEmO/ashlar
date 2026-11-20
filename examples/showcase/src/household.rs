//! The household catalogue: the furniture a generated village house is furnished from.
//!
//! [`Household`] is a worked [`Catalogue`]. Five of its pieces are the showcase's own
//! furnishings, turned to the catalogue's convention; the rest are simple pieces made for it:
//! a pendant lamp, a bench under coat pegs, a rug, a hearth and a kitchen range that stand to
//! the ceiling, a dresser of plates, a worktable, a wardrobe, a washstand, a tub, barrels,
//! crates, a desk with its stool, and a candle for the top of a chest or a table.
//!
//! Every part's origin is the middle of the back edge of its footprint on the floor, its front
//! faces `+Z`, and every element is interior and zoned to the room it was asked for, so the
//! portal culler hides the furniture with its room. The pendant is the one exception to the
//! origin: it hangs from its bulb, [`LAMP_DROP`] under the ceiling, which is where a game's
//! room light goes.
//!
//! A lived-in house has things lying about, so most pieces carry a little clutter of their
//! own: a runner, a jug, bowls and a loaf on the table, books and a sheet on the desk, a
//! folded blanket on the chest and across the foot of the bed, cups on the dresser, a pot on
//! its trivet in the hearth and tongs against it, a pan on the range's rail and a hat on the
//! last peg. It is geometry of the piece in a slot the piece already wears, in elements named
//! `clutter-*`, so it costs no placement, and the furnishing of every room stays what it was.
//!
//! The parts are [collated](ashlar::PartBuilder::collated), so a building that is not merged
//! draws each placement as one piece per material. In a merged building, as a generated house
//! is, the pieces are unioned into their storey's group instead.

use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::OnceLock;

use ashlar::furnish::{Catalogue, FurnishRoom, FurnitureItem, LAMP_DROP, Mount, RoomKind};
use ashlar::glam::DQuat;
use ashlar::{Collision, Element, Geometry, Part, Pose, UvMode, ValidationError, ZoneId};

use crate::furnishings::{bookshelf, refectory_table_set, storage_chest, wooden_bed};

/// The slots a household part wears.
pub const SLOTS: [&str; 11] = [
    "timber_frame",
    "metal",
    "linen",
    "cloth",
    "ceramic",
    "lamp",
    "shade",
    "embers",
    "book_red",
    "book_blue",
    "stone_plinth",
];

/// The showcase's household furniture as a [`Catalogue`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Household;

/// The hosts a candle may stand on, each its own item. Not the worktable, whose bowls and
/// loaf stand higher than the board a candle would stand on.
const CANDLE_HOSTS: [&str; 4] = ["chest", "dresser", "washstand", "desk"];

/// An item, built up from [`FurnitureItem::new`].
fn item(id: &str, size: [f64; 3], mount: Mount, kinds: &[RoomKind]) -> FurnitureItem {
    FurnitureItem {
        kinds: kinds.to_vec(),
        ..FurnitureItem::new(id, size, mount)
    }
}

#[allow(clippy::too_many_lines, reason = "the catalogue's items in one table")]
fn items() -> Vec<FurnitureItem> {
    use RoomKind::{Bath, Bedroom, Hall, Kitchen, Living, Store, Study};
    let mut items = vec![
        FurnitureItem {
            required: true,
            count: [1, 1],
            ..FurnitureItem::new("pendant", [0.40, 0.70, 0.40], Mount::Ceiling)
        },
        FurnitureItem {
            required: true,
            count: [1, 1],
            tall: true,
            ..item("bench-pegs", [1.20, 1.75, 0.40], Mount::Wall, &[Hall])
        },
        FurnitureItem {
            clearance: 0.5,
            ..item(
                "chest",
                [0.96, 0.49, 0.54],
                Mount::Wall,
                &[Hall, Bedroom, Store],
            )
        },
        FurnitureItem {
            count: [0, 2],
            tall: true,
            clearance: 0.6,
            ..item(
                "bookshelf",
                [1.42, 2.04, 0.38],
                Mount::Wall,
                &[Living, Study],
            )
        },
        FurnitureItem {
            min_area: 11.0,
            clearance: 0.3,
            weight: 2.0,
            ..item(
                "table-set",
                [1.92, 0.78, 1.60],
                Mount::Centre,
                &[Kitchen, Living],
            )
        },
        FurnitureItem {
            min_area: 6.0,
            flat: true,
            ..item(
                "rug",
                [1.80, 0.013, 1.25],
                Mount::Centre,
                &[Living, Bedroom, Hall],
            )
        },
        FurnitureItem {
            required: true,
            count: [1, 1],
            min_area: 12.0,
            to_ceiling: true,
            clearance: 0.4,
            ..item("hearth", [1.72, 2.68, 0.70], Mount::Wall, &[Living])
        },
        FurnitureItem {
            required: true,
            count: [1, 1],
            to_ceiling: true,
            clearance: 0.4,
            ..item("range", [1.40, 2.68, 0.67], Mount::Wall, &[Kitchen])
        },
        FurnitureItem {
            tall: true,
            clearance: 0.4,
            ..item("dresser", [1.40, 2.00, 0.51], Mount::Wall, &[Kitchen])
        },
        FurnitureItem {
            clearance: 0.4,
            ..item("worktable", [1.20, 0.95, 0.70], Mount::Wall, &[Kitchen])
        },
        FurnitureItem {
            required: true,
            count: [1, 1],
            clearance: 0.6,
            ..item("bed", [1.52, 1.06, 2.06], Mount::Wall, &[Bedroom])
        },
        FurnitureItem {
            tall: true,
            min_area: 9.0,
            clearance: 0.5,
            ..item("wardrobe", [1.10, 2.00, 0.60], Mount::Wall, &[Bedroom])
        },
        FurnitureItem {
            required: true,
            count: [1, 1],
            clearance: 0.3,
            ..item("washstand", [0.80, 0.85, 0.50], Mount::Wall, &[Bath])
        },
        FurnitureItem {
            clearance: 0.3,
            weight: 0.6,
            ..item(
                "bedroom-washstand",
                [0.80, 0.85, 0.50],
                Mount::Wall,
                &[Bedroom],
            )
        },
        FurnitureItem {
            min_area: 4.0,
            weight: 2.0,
            ..item("tub", [1.60, 0.60, 0.75], Mount::Corner, &[Bath])
        },
        FurnitureItem {
            count: [0, 3],
            ..item(
                "barrels",
                [0.60, 0.90, 0.60],
                Mount::Corner,
                &[Store, Kitchen],
            )
        },
        FurnitureItem {
            required: true,
            count: [1, 3],
            weight: 2.0,
            ..item("crates", [0.80, 0.70, 0.60], Mount::Wall, &[Store])
        },
        FurnitureItem {
            required: true,
            count: [1, 1],
            clearance: 0.3,
            ..item("desk", [1.10, 0.76, 0.60], Mount::Wall, &[Study])
        },
    ];
    for host in CANDLE_HOSTS {
        items.push(FurnitureItem {
            weight: 1.5,
            ..FurnitureItem::new(
                format!("candle-on-{host}"),
                [0.12, 0.30, 0.12],
                Mount::OnTop(host.into()),
            )
        });
    }
    items
}

impl Catalogue for Household {
    fn items(&self) -> &[FurnitureItem] {
        static ITEMS: OnceLock<Vec<FurnitureItem>> = OnceLock::new();
        ITEMS.get_or_init(items)
    }

    fn part(&self, item: &str, part_id: &str, room: &FurnishRoom) -> Result<Part, ValidationError> {
        let room_id = room.id.as_str();
        let zone = ZoneId::Room(room_id.into());
        // The ceiling's board hangs 2 cm under the clear height and its cornice's top is
        // there too, so a piece to the ceiling stops 5 mm short of both.
        let tall = room.height - 0.025;
        let part = match item {
            "pendant" => pendant(part_id, &zone),
            "bench-pegs" => bench_pegs(part_id, &zone),
            "chest" => with(
                reposed(storage_chest(part_id, room_id)?, PI, 0.268),
                chest_clutter(&zone),
            ),
            "bookshelf" => reposed(bookshelf(part_id, room_id)?, PI, 0.36),
            "table-set" => with(
                reposed(refectory_table_set(part_id, room_id)?, 0.0, 0.80),
                table_clutter(&zone),
            ),
            "bed" => with(
                reposed(wooden_bed(part_id, room_id)?, 0.0, 0.0),
                bed_clutter(&zone),
            ),
            "rug" => rug(part_id, &zone),
            "hearth" => hearth(part_id, &zone, tall),
            "range" => range(part_id, &zone, tall),
            "dresser" => dresser(part_id, &zone),
            "worktable" => worktable(part_id, &zone),
            "wardrobe" => wardrobe(part_id, &zone),
            "washstand" | "bedroom-washstand" => washstand(part_id, &zone),
            "tub" => tub(part_id, &zone),
            "barrels" => barrel(part_id, &zone),
            "crates" => crates(part_id, &zone),
            "desk" => desk(part_id, &zone),
            other if other.starts_with("candle-on-") => candle(part_id, &zone),
            other => {
                return Err(ValidationError {
                    path: format!("furnish.items[{other}]"),
                    reason: "the household catalogue has no such item".into(),
                });
            }
        };
        rebuilt(part, part_id)
    }
}

/// The part again, collated, with every element interior.
fn rebuilt(part: Part, id: &str) -> Result<Part, ValidationError> {
    let mut builder = Part::builder(id).collated();
    for mut element in part.elements {
        element.standalone = false;
        builder = builder.element(element.interior());
    }
    builder.build()
}

/// One of the showcase's furnishings turned a half turn or not about `+Y` and moved `back`
/// along its depth, so its origin is its back edge's middle and its front faces `+Z`.
fn reposed(mut part: Part, turn: f64, back: f64) -> Part {
    let shift = Pose::at([0.0, 0.0, back]).rotated(DQuat::from_rotation_y(turn));
    for element in &mut part.elements {
        let pose = element.geometry.pose;
        element.geometry = element.geometry.clone().placed(shift.compose(pose));
    }
    part
}

/// The part with `extra` elements added.
fn with(mut part: Part, extra: Vec<Element>) -> Part {
    part.elements.extend(extra);
    part
}

/// A box of `size` standing on `[x, y, z]`, the middle of its base, turned `yaw` about `+Y`.
fn turned(size: [f64; 3], at: [f64; 3], yaw: f64, bevel: f64) -> Geometry {
    Geometry::chamfered_cuboid(size, bevel).placed(
        Pose::at(at)
            .rotated(DQuat::from_rotation_y(yaw))
            .compose(Pose::at([-size[0] * 0.5, 0.0, -size[2] * 0.5])),
    )
}

/// A bowl of rim radius `r` standing on `[x, y, z]`.
fn bowl(at: [f64; 3], r: f64) -> Geometry {
    Geometry::revolve(
        [
            [0.0, 0.0],
            [r * 0.55, 0.0],
            [r, r * 0.55],
            [r * 0.9, r * 0.55],
            [r * 0.48, r * 0.12],
            [0.0, r * 0.12],
        ],
        18,
    )
    .placed(Pose::at(at))
}

/// A clutter element: `clutter-{id}` in `slot`, zoned to the room, box-mapped.
fn clutter(id: &str, geometry: Geometry, slot: &str, zone: &ZoneId) -> Element {
    element(&format!("clutter-{id}"), geometry, slot, zone)
}

/// What lies on the refectory table, whose top is at 0.77 m: a linen runner a little off its
/// line, a jug, two bowls and a loaf. Each is sunk a few millimetres into what it stands on,
/// each to its own depth, so no two faces lie in one plane.
fn table_clutter(zone: &ZoneId) -> Vec<Element> {
    let top = 0.768;
    vec![
        clutter(
            "runner",
            turned([1.60, 0.006, 0.34], [0.0, top, 0.80], 0.08, 0.002),
            "linen",
            zone,
        ),
        clutter(
            "jug",
            post([0.62, top - 0.003, 0.58], 0.055, 0.15),
            "ceramic",
            zone,
        ),
        clutter(
            "bowls",
            bowl([-0.30, top + 0.005, 0.86], 0.13).union(bowl([0.12, top + 0.005, 0.74], 0.09)),
            "ceramic",
            zone,
        ),
        clutter(
            "loaf",
            turned([0.26, 0.10, 0.15], [-0.62, top - 0.002, 1.13], 0.4, 0.04),
            "timber_frame",
            zone,
        ),
    ]
}

/// A folded blanket off the middle of the chest's lid, at 0.48 m.
fn chest_clutter(zone: &ZoneId) -> Vec<Element> {
    vec![clutter(
        "blanket",
        turned([0.52, 0.06, 0.34], [0.14, 0.477, 0.27], 0.12, 0.012),
        "cloth",
        zone,
    )]
}

/// A blanket across the foot of the bed, 0.12 m off its middle, on the mattress at 0.57 m.
fn bed_clutter(zone: &ZoneId) -> Vec<Element> {
    vec![clutter(
        "blanket",
        rounded([-0.50, 0.565, 1.30], [0.74, 0.60, 1.88], 0.012),
        "cloth",
        zone,
    )]
}

/// A box from `min` to `max`.
fn boxed(min: [f64; 3], max: [f64; 3]) -> Geometry {
    Geometry::cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]]).placed(Pose::at(min))
}

/// A box from `min` to `max` with its edges chamfered by `bevel`.
fn rounded(min: [f64; 3], max: [f64; 3], bevel: f64) -> Geometry {
    Geometry::chamfered_cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]], bevel)
        .placed(Pose::at(min))
}

/// An upright cylinder of `radius` standing on `[x, y, z]`, `height` tall.
fn post(at: [f64; 3], radius: f64, height: f64) -> Geometry {
    Geometry::cylinder(radius, height, 14).placed(Pose::at(at))
}

/// A cylinder of `radius` lying along `+X` from `[x, y, z]` (its axis), `length` long.
fn bar_x(at: [f64; 3], radius: f64, length: f64) -> Geometry {
    Geometry::cylinder(radius, length, 12)
        .placed(Pose::at(at).rotated(DQuat::from_rotation_z(-FRAC_PI_2)))
}

/// A cylinder of `radius` lying along `+Z` from `[x, y, z]` (its axis), `length` long.
fn bar_z(at: [f64; 3], radius: f64, length: f64) -> Geometry {
    Geometry::cylinder(radius, length, 12)
        .placed(Pose::at(at).rotated(DQuat::from_rotation_x(FRAC_PI_2)))
}

fn union(parts: impl IntoIterator<Item = Geometry>) -> Geometry {
    parts
        .into_iter()
        .reduce(Geometry::union)
        .expect("at least one solid")
}

/// An element in `slot`, zoned to the room, box-mapped.
fn element(id: &str, geometry: Geometry, slot: &str, zone: &ZoneId) -> Element {
    Element::new(id, geometry, slot)
        .uv(UvMode::Box)
        .zone(zone.clone())
        .interior()
}

/// A pendant: a canopy on the ceiling, a rod, a shade and a bulb. Its origin is the bulb,
/// [`LAMP_DROP`] under the slab; the canopy's top is sunk 5 mm into the ceiling's 2 cm board.
fn pendant(id: &str, zone: &ZoneId) -> Part {
    let top = LAMP_DROP - 0.005;
    let metal = union([
        post([0.0, top - 0.02, 0.0], 0.06, 0.02),
        post([0.0, 0.10, 0.0], 0.008, top - 0.12),
        post([0.0, 0.035, 0.0], 0.022, 0.07),
    ]);
    let shade = Geometry::revolve(
        [
            [0.0, 0.095],
            [0.0, 0.11],
            [0.07, 0.11],
            [0.20, -0.15],
            [0.185, -0.15],
            [0.06, 0.095],
        ],
        20,
    );
    Part::builder(id)
        .element(element("fitting", metal, "metal", zone))
        .element(element("shade", shade, "shade", zone))
        .element(element("bulb", Geometry::ball(0.042, 6), "lamp", zone))
        .build()
        .expect("the pendant is valid")
}

/// A hall bench under a rail of coat pegs, with two coats hung on it.
fn bench_pegs(id: &str, zone: &ZoneId) -> Part {
    let wood = union([
        rounded([-0.60, 0.42, 0.04], [0.60, 0.465, 0.40], 0.008),
        boxed([-0.57, 0.0, 0.06], [-0.53, 0.42, 0.38]),
        boxed([0.53, 0.0, 0.06], [0.57, 0.42, 0.38]),
        boxed([-0.53, 0.30, 0.07], [0.53, 0.36, 0.10]),
        rounded([-0.60, 1.58, 0.0], [0.60, 1.75, 0.03], 0.006),
    ]);
    let pegs = union([-0.42, -0.14, 0.14, 0.42].map(|x| bar_z([x, 1.665, 0.01], 0.012, 0.10)));
    let coats = union([
        rounded([-0.56, 0.98, 0.045], [-0.28, 1.70, 0.17], 0.04),
        rounded([0.02, 1.04, 0.045], [0.27, 1.70, 0.16], 0.04),
    ]);
    // A felt hat on the last peg, its crown over the peg's end and its brim to the wall.
    let hat = bar_z([0.42, 1.62, 0.035], 0.15, 0.012).union(bar_z([0.42, 1.62, 0.04], 0.085, 0.10));
    Part::builder(id)
        .element(element("bench", wood, "timber_frame", zone).collision(Collision::Bounds))
        .element(element("pegs", pegs, "metal", zone))
        .element(element("coats", coats, "cloth", zone))
        .element(clutter("hat", hat, "cloth", zone))
        .build()
        .expect("the bench is valid")
}

/// A woven rug, a millimetre off the floor so nothing standing on it shares its plane. It is
/// 1.70 x 1.10 m turned 0.09 rad, so it lies a little askew and still inside its 1.80 x 1.25 m
/// footprint.
fn rug(id: &str, zone: &ZoneId) -> Part {
    Part::builder(id)
        .element(element(
            "rug",
            turned([1.70, 0.012, 1.10], [0.0, 0.001, 0.625], 0.09, 0.004),
            "cloth",
            zone,
        ))
        .build()
        .expect("the rug is valid")
}

/// A stone hearth whose breast reaches `top`, with an oak mantel, logs and embers.
fn hearth(id: &str, zone: &ZoneId, top: f64) -> Part {
    let stone = union([
        boxed([-0.80, 0.0, 0.0], [0.80, top, 0.55]),
        rounded([-0.80, 0.0, 0.50], [0.80, 0.10, 0.70], 0.01),
    ])
    .subtract(boxed([-0.45, 0.12, 0.08], [0.45, 0.86, 0.80]));
    let oak = union([
        rounded([-0.86, 0.95, 0.42], [0.86, 1.07, 0.68], 0.012),
        bar_x([-0.32, 0.19, 0.27], 0.06, 0.60),
        bar_x([-0.26, 0.29, 0.33], 0.05, 0.50),
    ]);
    Part::builder(id)
        .element(element("breast", stone, "stone_plinth", zone).collision(Collision::Bounds))
        .element(element("mantel_and_logs", oak, "timber_frame", zone))
        .element(element(
            "embers",
            rounded([-0.30, 0.12, 0.16], [0.30, 0.165, 0.46], 0.01),
            "embers",
            zone,
        ))
        .element(clutter(
            "pot",
            hearth_pot().union(coal_lumps([0.0, 0.165, 0.31], [0.56, 0.26])),
            "metal",
            zone,
        ))
        .build()
        .expect("the hearth is valid")
}

/// Burnt lumps lying on an ember bed whose top is centred at `at` and `size` across in X and
/// Z: dark iron-black blocks, each turned and tipped its own way and sunk a centimetre into
/// the bed, so the glow shows between them and the bed reads as coals and not as a slab.
pub fn coal_lumps(at: [f64; 3], size: [f64; 2]) -> Geometry {
    // Each lump: its place as a share of the bed either side of the middle, its edge in
    // metres, and its turn and tip in radians.
    const LUMPS: [(f64, f64, f64, f64, f64); 9] = [
        (-0.84, -0.30, 0.070, 0.4, 0.25),
        (-0.52, 0.42, 0.055, 1.1, -0.20),
        (-0.28, -0.55, 0.080, 0.2, 0.15),
        (-0.05, 0.20, 0.060, 0.9, 0.30),
        (0.20, -0.25, 0.075, 1.4, -0.25),
        (0.40, 0.50, 0.050, 0.6, 0.20),
        (0.62, -0.48, 0.065, 0.1, -0.15),
        (0.86, 0.15, 0.058, 1.2, 0.28),
        (0.05, -0.70, 0.045, 0.8, 0.10),
    ];
    union(LUMPS.map(|(x, z, edge, turn, tip)| {
        Geometry::cuboid([edge, edge * 0.7, edge * 0.85]).placed(
            Pose::at([
                at[0] + x * size[0] * 0.5 - edge * 0.5,
                at[1] - 0.01,
                at[2] + z * size[1] * 0.5 - edge * 0.4,
            ])
            .rotated(DQuat::from_rotation_y(turn))
            .rotated(DQuat::from_rotation_x(tip)),
        )
    }))
}

/// An iron pot on a trivet over the hearth's logs, and a pair of tongs leaning on the breast
/// beside the opening, their foot on the slab.
fn hearth_pot() -> Geometry {
    let mut iron = vec![
        post([0.0, 0.385, 0.36], 0.15, 0.015),
        post([0.0, 0.395, 0.36], 0.12, 0.15),
    ];
    for k in 0..3 {
        let a = f64::from(k) * 2.0 * PI / 3.0 + 0.3;
        iron.push(post(
            [0.13 * a.cos(), 0.115, 0.36 + 0.13 * a.sin()],
            0.008,
            0.28,
        ));
    }
    // Leaning back 0.136 rad, from the slab at z 0.66 to the breast's face at 0.55.
    let lean = DQuat::from_rotation_x(-0.136);
    for x in [0.645, 0.675] {
        iron.push(
            Geometry::cylinder(0.007, 0.77, 8).placed(Pose::at([x, 0.095, 0.66]).rotated(lean)),
        );
    }
    union(iron)
}

/// A kitchen range: an iron stove in a stone alcove whose breast reaches `top`, a shelf over
/// it, pots on the plate and the fire showing through its door.
fn range(id: &str, zone: &ZoneId, top: f64) -> Part {
    let stone = boxed([-0.70, 0.0, 0.0], [0.70, top, 0.45])
        .subtract(boxed([-0.56, -0.01, 0.10], [0.56, 1.22, 0.50]));
    let iron = union([
        rounded([-0.50, 0.0, 0.12], [0.50, 0.80, 0.62], 0.01),
        rounded([-0.53, 0.80, 0.10], [0.53, 0.84, 0.66], 0.006),
        bar_x([-0.46, 0.70, 0.66], 0.010, 0.92),
    ])
    .subtract(boxed([-0.40, 0.30, 0.585], [-0.10, 0.55, 0.70]));
    let shelf = rounded([-0.68, 1.32, 0.40], [0.68, 1.37, 0.66], 0.006);
    let pots = union([
        post([-0.24, 0.84, 0.36], 0.12, 0.16),
        post([0.25, 0.84, 0.38], 0.09, 0.12),
    ]);
    Part::builder(id)
        .element(element("breast", stone, "stone_plinth", zone).collision(Collision::Bounds))
        .element(element("stove", iron, "metal", zone).collision(Collision::Bounds))
        .element(element("shelf", shelf, "timber_frame", zone))
        .element(element("pots", pots, "ceramic", zone))
        .element(element(
            "fire",
            boxed([-0.39, 0.31, 0.59], [-0.11, 0.54, 0.60]),
            "embers",
            zone,
        ))
        .element(clutter(
            "pan",
            // Flat against the oven's front behind the rail, its handle up over the rail.
            bar_z([0.26, 0.50, 0.624], 0.11, 0.024)
                .union(boxed([0.245, 0.60, 0.628], [0.275, 0.715, 0.645])),
            "metal",
            zone,
        ))
        .build()
        .expect("the range is valid")
}

/// A kitchen dresser: a cupboard base, a rack of two shelves, plates and two jugs.
fn dresser(id: &str, zone: &ZoneId) -> Part {
    let wood = union([
        rounded([-0.70, 0.0, 0.0], [0.70, 0.85, 0.50], 0.01),
        boxed([-0.66, 0.85, 0.0], [0.66, 1.97, 0.03]),
        boxed([-0.66, 0.85, 0.0], [-0.62, 1.97, 0.26]),
        boxed([0.62, 0.85, 0.0], [0.66, 1.97, 0.26]),
        boxed([-0.62, 1.25, 0.03], [0.62, 1.275, 0.255]),
        boxed([-0.62, 1.62, 0.03], [0.62, 1.645, 0.255]),
        rounded([-0.70, 1.97, -0.0], [0.70, 2.00, 0.29], 0.004),
    ])
    .subtract(boxed([-0.004, 0.08, 0.49], [0.004, 0.78, 0.52]));
    let mut plates = Vec::new();
    for shelf in [1.275, 1.645] {
        for x in [-0.45, -0.17, 0.11, 0.39] {
            plates.push(
                Geometry::cylinder(0.105, 0.014, 18).placed(
                    Pose::at([x + 0.04, shelf + 0.112, 0.045])
                        .rotated(DQuat::from_rotation_x(FRAC_PI_2)),
                ),
            );
        }
    }
    plates.push(post([-0.40, 0.85, 0.30], 0.065, 0.18));
    plates.push(post([0.42, 0.85, 0.28], 0.055, 0.14));
    let handles = union([
        bar_z([-0.08, 0.55, 0.49], 0.012, 0.03),
        bar_z([0.08, 0.55, 0.49], 0.012, 0.03),
    ]);
    // Two cups on the lower shelf, in front of its plates.
    let cups = union([(-0.30, 0.18), (0.27, 0.16)].map(|(x, z)| post([x, 1.273, z], 0.04, 0.08)));
    Part::builder(id)
        .element(element("cupboard", wood, "timber_frame", zone).collision(Collision::Bounds))
        .element(element("crockery", union(plates), "ceramic", zone))
        .element(clutter("cups", cups, "ceramic", zone))
        .element(element("handles", handles, "metal", zone))
        .build()
        .expect("the dresser is valid")
}

/// A worktable with bowls and a loaf on it.
fn worktable(id: &str, zone: &ZoneId) -> Part {
    let mut wood = vec![rounded([-0.60, 0.80, 0.0], [0.60, 0.85, 0.70], 0.008)];
    for (x, z) in [(-0.55, 0.05), (0.49, 0.05), (-0.55, 0.59), (0.49, 0.59)] {
        wood.push(boxed([x, 0.0, z], [x + 0.06, 0.80, z + 0.06]));
    }
    wood.push(boxed([-0.55, 0.14, 0.30], [0.55, 0.18, 0.34]));
    let bowl = |x: f64, z: f64, r: f64| {
        Geometry::revolve(
            [
                [0.0, 0.0],
                [r * 0.55, 0.0],
                [r, r * 0.55],
                [r * 0.9, r * 0.55],
                [r * 0.48, r * 0.12],
                [0.0, r * 0.12],
            ],
            18,
        )
        .placed(Pose::at([x, 0.85, z]))
    };
    let loaf = rounded([0.18, 0.85, 0.30], [0.46, 0.95, 0.46], 0.04);
    Part::builder(id)
        .element(
            element("table", union(wood).union(loaf), "timber_frame", zone)
                .collision(Collision::Bounds),
        )
        .element(element(
            "bowls",
            bowl(-0.32, 0.38, 0.15).union(bowl(-0.05, 0.22, 0.10)),
            "ceramic",
            zone,
        ))
        .build()
        .expect("the worktable is valid")
}

/// A two-door wardrobe on a plinth.
fn wardrobe(id: &str, zone: &ZoneId) -> Part {
    let wood = union([
        boxed([-0.52, 0.0, 0.03], [0.52, 0.08, 0.55]),
        rounded([-0.55, 0.08, 0.0], [0.55, 1.94, 0.58], 0.01),
        rounded([-0.55, 1.94, 0.0], [0.55, 2.00, 0.60], 0.006),
    ])
    .subtract(boxed([-0.004, 0.16, 0.57], [0.004, 1.86, 0.60]));
    let handles = union([
        bar_z([-0.06, 1.05, 0.565], 0.011, 0.04),
        bar_z([0.06, 1.05, 0.565], 0.011, 0.04),
    ]);
    Part::builder(id)
        .element(element("carcass", wood, "timber_frame", zone).collision(Collision::Bounds))
        .element(element("handles", handles, "metal", zone))
        .build()
        .expect("the wardrobe is valid")
}

/// A washstand with a basin and a jug.
fn washstand(id: &str, zone: &ZoneId) -> Part {
    let mut wood = vec![rounded([-0.40, 0.70, 0.0], [0.40, 0.73, 0.50], 0.006)];
    for (x, z) in [(-0.37, 0.02), (0.32, 0.02), (-0.37, 0.43), (0.32, 0.43)] {
        wood.push(boxed([x, 0.0, z], [x + 0.05, 0.70, z + 0.05]));
    }
    wood.push(boxed([-0.37, 0.16, 0.07], [0.37, 0.19, 0.43]));
    let basin = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.08, 0.0],
            [0.17, 0.095],
            [0.155, 0.10],
            [0.07, 0.015],
            [0.0, 0.015],
        ],
        20,
    )
    .placed(Pose::at([-0.08, 0.73, 0.25]));
    let jug = post([0.25, 0.73, 0.18], 0.055, 0.12);
    Part::builder(id)
        .element(element("stand", union(wood), "timber_frame", zone).collision(Collision::Bounds))
        .element(element("basin_and_jug", basin.union(jug), "ceramic", zone))
        .build()
        .expect("the washstand is valid")
}

/// A tub on four iron feet.
fn tub(id: &str, zone: &ZoneId) -> Part {
    let body = rounded([-0.80, 0.08, 0.0], [0.80, 0.60, 0.75], 0.05).subtract(rounded(
        [-0.72, 0.16, 0.08],
        [0.72, 0.70, 0.67],
        0.06,
    ));
    let feet = union(
        [(-0.66, 0.14), (0.66, 0.14), (-0.66, 0.61), (0.66, 0.61)]
            .map(|(x, z)| post([x, 0.0, z], 0.035, 0.085)),
    );
    Part::builder(id)
        .element(element("tub", body, "ceramic", zone).collision(Collision::Bounds))
        .element(element("feet", feet, "metal", zone))
        .build()
        .expect("the tub is valid")
}

/// A barrel with three iron hoops.
fn barrel(id: &str, zone: &ZoneId) -> Part {
    let (r0, r1, h) = (0.245, 0.285, 0.90);
    // The stave's radius at height y: a bulge from r0 at the ends to r1 at the middle.
    let radius = |y: f64| {
        let t = (y / h - 0.5) * 2.0;
        r1 - (r1 - r0) * t * t
    };
    let mut profile = vec![[0.0, 0.0]];
    for k in 0..=8 {
        let y = h * f64::from(k) / 8.0;
        profile.push([radius(y), y]);
    }
    profile.push([0.0, h]);
    let staves = Geometry::revolve(profile, 20).placed(Pose::at([0.0, 0.0, 0.30]));
    let hoop = |y: f64| {
        let r = radius(y + 0.02);
        Geometry::revolve(
            [
                [r - 0.012, y],
                [r + 0.008, y],
                [r + 0.008, y + 0.04],
                [r - 0.012, y + 0.04],
            ],
            20,
        )
        .placed(Pose::at([0.0, 0.0, 0.30]))
    };
    Part::builder(id)
        .element(element("staves", staves, "timber_frame", zone).collision(Collision::Bounds))
        .element(element(
            "hoops",
            union([hoop(0.09), hoop(0.43), hoop(0.77)]),
            "metal",
            zone,
        ))
        .build()
        .expect("the barrel is valid")
}

/// Two crates, one on the other.
fn crates(id: &str, zone: &ZoneId) -> Part {
    let groove = |crate_box: Geometry, x: [f64; 2], y: f64, z: f64| {
        crate_box.subtract(boxed([x[0], y, z - 0.01], [x[1], y + 0.012, z + 0.01]))
    };
    let lower = groove(
        groove(
            rounded([-0.40, 0.0, 0.0], [0.40, 0.38, 0.60], 0.012),
            [-0.41, 0.41],
            0.12,
            0.60,
        ),
        [-0.41, 0.41],
        0.25,
        0.60,
    );
    let upper = groove(
        rounded([-0.30, 0.38, 0.07], [0.27, 0.70, 0.52], 0.012),
        [-0.31, 0.28],
        0.53,
        0.52,
    );
    Part::builder(id)
        .element(
            element("crates", lower.union(upper), "timber_frame", zone)
                .collision(Collision::Bounds),
        )
        .build()
        .expect("the crates are valid")
}

/// A writing desk with a pedestal of drawers and a stool tucked under it.
fn desk(id: &str, zone: &ZoneId) -> Part {
    let wood = union([
        rounded([-0.55, 0.72, 0.0], [0.55, 0.76, 0.60], 0.006),
        rounded([0.18, 0.0, 0.02], [0.53, 0.72, 0.58], 0.008),
        boxed([-0.53, 0.0, 0.03], [-0.48, 0.72, 0.08]),
        boxed([-0.53, 0.0, 0.52], [-0.48, 0.72, 0.57]),
        boxed([-0.48, 0.60, 0.04], [0.18, 0.66, 0.07]),
    ])
    .subtract(boxed([0.20, 0.25, 0.57], [0.51, 0.262, 0.60]))
    .subtract(boxed([0.20, 0.48, 0.57], [0.51, 0.492, 0.60]));
    let mut stool = vec![rounded([-0.32, 0.42, 0.24], [-0.02, 0.46, 0.54], 0.01)];
    for (x, z) in [(-0.30, 0.26), (-0.07, 0.26), (-0.30, 0.49), (-0.07, 0.49)] {
        stool.push(boxed([x, 0.0, z], [x + 0.03, 0.42, z + 0.03]));
    }
    let knobs = union([0.36, 0.60].map(|y| bar_z([0.355, y, 0.575], 0.012, 0.03)));
    // Three books stacked askew, red, blue and red, and a sheet of paper beside them.
    let book = |y: f64, yaw: f64| turned([0.22, 0.034, 0.16], [-0.30, y, 0.24], yaw, 0.003);
    let red = book(0.758, 0.10).union(book(0.824, 0.22));
    let blue = book(0.791, -0.12);
    Part::builder(id)
        .element(element("desk", wood, "timber_frame", zone).collision(Collision::Bounds))
        .element(element("stool", union(stool), "timber_frame", zone))
        .element(element("knobs", knobs, "metal", zone))
        .element(clutter("books_red", red, "book_red", zone))
        .element(clutter("books_blue", blue, "book_blue", zone))
        .element(clutter(
            "sheet",
            turned([0.21, 0.004, 0.30], [0.12, 0.758, 0.32], -0.2, 0.001),
            "linen",
            zone,
        ))
        .build()
        .expect("the desk is valid")
}

/// A candle in an iron holder, its flame in the lamp slot.
fn candle(id: &str, zone: &ZoneId) -> Part {
    let holder = union([
        post([0.0, 0.0, 0.06], 0.055, 0.015),
        post([0.0, 0.015, 0.06], 0.011, 0.09),
        post([0.0, 0.105, 0.06], 0.03, 0.012),
    ]);
    Part::builder(id)
        .element(element("holder", holder, "metal", zone))
        .element(element(
            "wax",
            post([0.0, 0.117, 0.06], 0.018, 0.15),
            "linen",
            zone,
        ))
        .element(element(
            "flame",
            Geometry::ball(0.013, 5).placed(Pose::at([0.0, 0.283, 0.06])),
            "lamp",
            zone,
        ))
        .build()
        .expect("the candle is valid")
}
