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
//! The bed, the chest, the barrels, the crates, the candles and the rug are the reference
//! things' families ([`crate::things`]), made at the catalogue's sizes: an oak bed made up
//! with a draped sheet and blanket, an oak chest bound in iron with its lid on a hinge, a
//! seamed and hooped barrel, two boarded crates, a candle in a turned stick and a woven rug.
//!
//! What lies on the furniture is placed by the things' dress rules, so the pieces a rule
//! dresses carry the surfaces it puts things on: a shelf of the bookcase or the dresser, the
//! table's top and a seat at each place round it, the desk's top, a fixed chest's lid, the
//! hearth's mantel, the range's plate, the worktable's top and the floor under it, the
//! wardrobe's top, the washstand beside its basin and a barrel's lid. The hearth's crane and
//! the bench's pegs are hooks a rule hangs things from (`hook-0`, `peg-0` to `peg-4`). What no
//! rule places is still the piece's own geometry, in elements named `clutter-*`: tongs against
//! the hearth and a pan on the range's rail.
//!
//! The parts are [collated](ashlar::PartBuilder::collated), so a building that is not merged
//! draws each placement as one piece per material. In a merged building, as a generated house
//! is, the pieces are unioned into their storey's group instead.

use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::{Arc, OnceLock};

use ashlar::furnish::{Catalogue, FurnishRoom, FurnitureItem, LAMP_DROP, Mount, RoomKind};
use ashlar::glam::DQuat;
use ashlar::{
    Collision, Element, Geometry, Part, Pose, Shape, Socket, SocketSurface, UvMode, UvTransform,
    ValidationError, ZoneId,
};
use ashlar_things::{Family, ThingRequest, Value};

use crate::furnishings::bookshelf_carcass;
use crate::things::{self, Style, bed::Bed, chest::Chest};

/// The slots a household part wears.
pub const SLOTS: [&str; 26] = [
    "timber_frame",
    "furniture",
    "furniture_inner",
    "end_grain",
    "iron",
    "mattress",
    "sheet",
    "pillow",
    "blanket_madder",
    "blanket_indigo",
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
    // The families the barrels, crates, candles and the range's crock are made of.
    "cast_iron",
    "pewter",
    "pitch",
    "tallow",
    "rope",
    "stoneware",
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
            "chest" => chest(room_id, false)?,
            "bookshelf" => with_sockets(
                reposed(
                    upright_grain(furniture(bookshelf_carcass(part_id, room_id)?)),
                    PI,
                    0.36,
                ),
                shelf_sockets(),
            ),
            "table-set" => with_sockets(
                reposed(table_set(part_id, &zone), 0.0, 0.80),
                table_sockets(),
            ),
            "bed" => bed(room_id)?,
            "rug" => rug(room_id)?,
            "hearth" => hearth(part_id, &zone, tall),
            "range" => range(part_id, &zone, tall),
            "dresser" => dresser(part_id, &zone),
            "worktable" => worktable(part_id, &zone),
            "wardrobe" => wardrobe(part_id, &zone),
            "washstand" | "bedroom-washstand" => washstand(part_id, &zone),
            "tub" => tub(part_id, &zone),
            "barrels" => barrel(room_id)?,
            "crates" => crates(room_id)?,
            "desk" => desk(part_id, &zone),
            other if other.starts_with("candle-on-") => candle(room_id, &zone)?,
            other => {
                return Err(ValidationError {
                    path: format!("furnish.items[{other}]"),
                    reason: "the household catalogue has no such item".into(),
                });
            }
        };
        rebuilt(part, part_id, &zone)
    }
}

/// The part again, collated, with every element interior and in the room, and its sockets
/// and joints kept. Elements on a joint and grid cloth stay their own meshes; the rest union
/// into the storey.
pub(crate) fn rebuilt(part: Part, id: &str, zone: &ZoneId) -> Result<Part, ValidationError> {
    let mut builder = Part::builder(id).collated();
    for mut element in part.elements {
        element.standalone = element.joint.is_some() || has_grid(&element.geometry);
        element.zone = zone.clone();
        builder = builder.element(element.interior());
    }
    for socket in part.sockets {
        builder = builder.socket(socket);
    }
    for joint in part.joints {
        builder = builder.joint(joint);
    }
    builder.build()
}

/// Whether any solid of `geometry` is a grid: draped cloth or a cushion.
fn has_grid(geometry: &Geometry) -> bool {
    match &geometry.shape {
        Shape::Grid { .. } => true,
        Shape::Difference { solid, .. }
        | Shape::Array { solid, .. }
        | Shape::Mirror { solid, .. }
        | Shape::Deform { solid, .. } => has_grid(solid),
        Shape::Union { solids } | Shape::Intersection { solids } => solids.iter().any(has_grid),
        _ => false,
    }
}

/// One of the showcase's furnishings turned a half turn or not about `+Y` and moved `back`
/// along its depth, so its origin is its back edge's middle and its front faces `+Z`. Its
/// sockets and joints move with it.
fn reposed(mut part: Part, turn: f64, back: f64) -> Part {
    let shift = Pose::at([0.0, 0.0, back]).rotated(DQuat::from_rotation_y(turn));
    for element in &mut part.elements {
        let pose = element.geometry.pose;
        element.geometry = element.geometry.clone().placed(shift.compose(pose));
    }
    for socket in &mut part.sockets {
        socket.pose = shift.compose(socket.pose);
    }
    for joint in &mut part.joints {
        joint.frame = shift.compose(joint.frame);
    }
    part
}

/// A cottage piece in the household's furniture oak: the cottage draws its table and
/// bookcase in the frame's timber, which in a house is the beams' and floor's board
/// pattern, so a table there read as a floor. The bed and chest wear `furniture` already.
fn furniture(mut part: Part) -> Part {
    for element in &mut part.elements {
        if element.material_slot == "timber_frame" {
            "furniture".clone_into(&mut element.material_slot);
        }
    }
    part
}

/// The part with its box-mapped wood turned a quarter, so the grain runs up it: a bookcase
/// is mostly its two sides and its back, boards stood on end, and grain across them reads
/// as planking laid sideways.
fn upright_grain(mut part: Part) -> Part {
    for element in &mut part.elements {
        if element.material_slot == "furniture" {
            element.uv_transform = UvTransform::IDENTITY.rotated(90.0);
        }
    }
    part
}

/// The part with `sockets` added.
fn with_sockets(mut part: Part, sockets: Vec<Socket>) -> Part {
    part.sockets.extend(sockets);
    part
}

/// A seed from a room's id, the same on every build: what tells one room's bed or chest from
/// the next.
fn room_seed(room: &str) -> u64 {
    ashlar_things::fnv1a(room)
}

/// The household bed: a `village:bed` the catalogue's size, its frame and bedding drawn
/// from the room, made up seven times in ten and slept in otherwise.
fn bed(room: &str) -> Result<Part, ValidationError> {
    let seed = room_seed(room);
    let bedding = if seed % 10 < 7 { "made" } else { "slept-in" };
    let request = ThingRequest::seeded(seed)
        .with_param("width", Value::Float(1.52))
        .with_param("length", Value::Float(2.06))
        .with_param("head", Value::Float(1.06))
        .with_param("pillows", Value::Int(2))
        .with_state("bedding", bedding);
    Ok(Bed::new().make(&request)?.part)
}

/// The household chest: a `village:chest` the catalogue's size, its lid on a hinge or, when
/// `fixed`, fast with a surface on top.
///
/// # Errors
///
/// What the family refuses.
pub fn chest(room: &str, fixed: bool) -> Result<Part, ValidationError> {
    let request = ThingRequest::seeded(room_seed(room))
        .with_param("width", Value::Float(0.96))
        .with_param("depth", Value::Float(0.54))
        .with_param("height", Value::Float(0.49))
        .with_param("lid", Value::Choice("flat".into()))
        .with_state("lid", if fixed { "fixed" } else { "hinged" });
    Ok(Chest::new().make(&request)?.part)
}

/// The bookcase's four shelves as surfaces, after it is turned to face `+Z`: each from the
/// back panel to the shelf's front edge, between the stiles, as high as the next shelf.
fn shelf_sockets() -> Vec<Socket> {
    let tops = [0.136, 0.596, 1.056, 1.516];
    let ceilings = [0.56, 1.02, 1.48, 1.98];
    tops.iter()
        .zip(ceilings)
        .enumerate()
        .map(|(k, (&top, ceiling))| {
            Socket::surface(
                format!("shelf-{k}"),
                Pose::at([0.0, top, 0.20]),
                SocketSurface::new([1.22, 0.29])
                    .clear(ceiling - top - 0.01)
                    .holding(["book"]),
            )
        })
        .collect()
}

/// The refectory table's top, and a seat at each place: three to a bench, at the board's
/// edge, `+Z` into the table and `+X` to the sitter's left.
fn table_sockets() -> Vec<Socket> {
    let top = 0.77;
    let mut sockets = vec![Socket::surface(
        "top",
        Pose::at([0.0, top, 0.80]),
        SocketSurface::new([1.84, 0.84]),
    )];
    let mut n = 0;
    for (z, turn) in [(0.36, 0.0), (1.24, PI)] {
        for x in [-0.6, 0.0, 0.6] {
            sockets.push(Socket::new(
                format!("seat-{n}"),
                Pose::at([x, top, z]).rotated(DQuat::from_rotation_y(turn)),
            ));
            n += 1;
        }
    }
    sockets
}

/// A clutter element: `clutter-{id}` in `slot`, zoned to the room, box-mapped.
fn clutter(id: &str, geometry: Geometry, slot: &str, zone: &ZoneId) -> Element {
    element(&format!("clutter-{id}"), geometry, slot, zone)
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

/// A box from `min` to `max` with every edge rounded by `radius` in two steps: for what a
/// hand rests on, a table's top or a seat, where a chamfer still reads as a sawn box.
fn eased(min: [f64; 3], max: [f64; 3], radius: f64) -> Geometry {
    Geometry::rounded_box(
        [max[0] - min[0], max[1] - min[1], max[2] - min[2]],
        radius,
        2,
    )
    .placed(Pose::at(min))
}

/// A board sawn to `outline`, drawn in `[z, y]`, `thick` along `+X` from `x`, its arrises
/// chamfered by `bevel` (none at zero): a trestle's end, a bench's leg.
fn sawn_across(outline: &[[f64; 2]], x: f64, thick: f64, bevel: f64) -> Geometry {
    // The extrusion runs up its own Y; turn it so that runs along +X, the outline's first
    // axis along +Z and its second along +Y.
    let turn = DQuat::from_mat3(&ashlar::glam::DMat3::from_cols(
        ashlar::glam::DVec3::Z,
        ashlar::glam::DVec3::X,
        ashlar::glam::DVec3::Y,
    ));
    let board = Geometry::extrude(outline.iter().copied(), thick);
    if bevel > 0.0 {
        board.with_cap_bevel(ashlar::CapBevel::chamfer(bevel))
    } else {
        board
    }
    .placed(Pose::at([x, 0.0, 0.0]).rotated(turn))
}

/// `outline` and its mirror in `z = 0`, as one closed outline: the half is drawn from the
/// bottom middle out and up to the top middle, neither end on the axis.
fn mirrored_outline(half: &[[f64; 2]]) -> Vec<[f64; 2]> {
    half.iter()
        .copied()
        .chain(half.iter().rev().map(|p| [-p[0], p[1]]))
        .collect()
}

/// A trestle table and its two benches, in the frame the cottage's refectory set is drawn
/// in: the top's middle over the origin, 0.77 m up, a bench 0.66 m to each side.
///
/// The table is joinery, not boxes: a board top with its edges eased, two trestle ends sawn
/// to a waist, and a stretcher through both held by a wedge each side. Each bench is a plank on two legs with a V sawn out of the foot.
fn table_set(id: &str, zone: &ZoneId) -> Part {
    // The boards are chamfered, not rounded: a living room's triangles are spent on its
    // books, and a 14 mm chamfer under a lamp reads as an eased edge from a seat away.
    let mut wood = vec![rounded([-0.95, 0.72, -0.44], [0.95, 0.77, 0.44], 0.014)];
    let trestle = mirrored_outline(&[
        [0.10, 0.0],
        [0.34, 0.0],
        [0.34, 0.06],
        [0.21, 0.10],
        [0.12, 0.22],
        [0.105, 0.45],
        [0.15, 0.59],
        [0.30, 0.655],
        [0.30, 0.722],
    ]);
    // The foot is relieved in the middle, so the end stands on two toes.
    let trestle: Vec<[f64; 2]> = trestle
        .into_iter()
        .chain([[-0.07, 0.035], [0.07, 0.035]])
        .collect();
    for x in [-0.74, 0.67] {
        wood.push(sawn_across(&trestle, x, 0.07, 0.008));
    }
    // The stretcher, through both ends and past them, and the wedges that draw it tight.
    wood.push(boxed([-0.86, 0.24, -0.028], [0.86, 0.34, 0.028]));
    for x in [-0.775, 0.74] {
        wood.push(boxed([x, 0.205, -0.014], [x + 0.035, 0.375, 0.014]));
    }
    let leg = mirrored_outline(&[[0.05, 0.0], [0.125, 0.0], [0.105, 0.415]]);
    let leg: Vec<[f64; 2]> = leg
        .into_iter()
        .chain([[-0.014, 0.1], [0.014, 0.1]])
        .collect();
    for bz in [-0.66, 0.66] {
        wood.push(rounded(
            [-0.84, 0.412, bz - 0.14],
            [0.84, 0.46, bz + 0.14],
            0.012,
        ));
        for x in [-0.66, 0.61] {
            let sawn = sawn_across(&leg, x, 0.05, 0.0);
            let pose = Pose::at([0.0, 0.0, bz]).compose(sawn.pose);
            wood.push(sawn.placed(pose));
        }
    }
    Part::builder(id)
        .element(
            element("woodwork", Geometry::union_all(wood), "furniture", zone)
                .collision(Collision::Bounds),
        )
        .build()
        .expect("the table set is valid")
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

/// The bench's pegs, along its rail: where each stands across the rail.
const BENCH_PEGS: [f64; 5] = [-0.48, -0.24, 0.0, 0.24, 0.48];

/// A hall bench under a rail of five coat pegs. Each peg's top, short of its end, is a hook
/// socket `peg-{k}`, `+Z` out of the wall, which the `pegs-garments` rule hangs cloaks and a
/// hat from.
fn bench_pegs(id: &str, zone: &ZoneId) -> Part {
    let wood = union([
        rounded([-0.60, 0.42, 0.04], [0.60, 0.465, 0.40], 0.008),
        boxed([-0.57, 0.0, 0.06], [-0.53, 0.42, 0.38]),
        boxed([0.53, 0.0, 0.06], [0.57, 0.42, 0.38]),
        boxed([-0.53, 0.30, 0.07], [0.53, 0.36, 0.10]),
        rounded([-0.60, 1.58, 0.0], [0.60, 1.75, 0.03], 0.006),
    ]);
    let pegs = union(BENCH_PEGS.map(|x| bar_z([x, 1.665, 0.01], 0.012, 0.10)));
    let mut part = Part::builder(id)
        .element(element("bench", wood, "furniture", zone).collision(Collision::Bounds))
        .element(element("pegs", pegs, "metal", zone));
    for (k, x) in BENCH_PEGS.into_iter().enumerate() {
        part = part.socket(Socket::new(
            format!("peg-{k}"),
            Pose::at([x, 1.665 + 0.012, 0.10]),
        ));
    }
    part.build().expect("the bench is valid")
}

/// The reference family `id`, from the village kit.
pub(crate) fn family(id: &str) -> Arc<dyn Family> {
    static KIT: OnceLock<ashlar_things::Kit> = OnceLock::new();
    KIT.get_or_init(|| things::kit(Style::Village))
        .get(id)
        .cloned()
        .unwrap_or_else(|| panic!("the village kit has {id}"))
}

/// The made part of `request` from the family `id`, its elements and sockets moved by
/// `offset` so it stands where the catalogue item's footprint wants it.
///
/// A family that takes `detail = merged` is asked for it: a catalogue piece is unioned into its
/// storey in a generated house, which is where the catalogue is used, so it is set dressing.
fn made(id: &str, request: &ThingRequest, offset: [f64; 3]) -> Result<Part, ValidationError> {
    let family = family(id);
    let takes = family.params().iter().any(|spec| {
        spec.name == "detail"
            && matches!(spec.range, ashlar_things::ParamRange::Choice(names) if names.contains(&"merged"))
    });
    let mut request = request.clone();
    if takes {
        request
            .params
            .insert("detail".into(), Value::Choice("merged".into()));
    }
    let mut part = family.make(&request)?.part;
    let shift = Pose::at(offset);
    for element in &mut part.elements {
        element.geometry = element
            .geometry
            .clone()
            .placed(shift.compose(element.geometry.pose));
    }
    for socket in &mut part.sockets {
        socket.pose = shift.compose(socket.pose);
    }
    for joint in &mut part.joints {
        joint.frame = shift.compose(joint.frame);
    }
    Ok(part)
}

/// A woven rug, a `village:rug` the catalogue's 1.80 by 1.25 m, its pattern and its curled
/// corner drawn from the room.
fn rug(room: &str) -> Result<Part, ValidationError> {
    let request = ThingRequest::seeded(room_seed(room))
        .with_param("width", Value::Float(1.80))
        .with_param("depth", Value::Float(1.25));
    made("village:rug", &request, [0.0; 3])
}

/// Where the hearth's crane holds its pot: the hook at the end of its arm, over the fire.
pub const CRANE_HOOK: [f64; 3] = [0.0, 0.83, 0.33];

/// A stone hearth whose breast reaches `top`, with an oak mantel, logs and embers, and an
/// iron crane on a post at the opening's side whose arm swings a pot over the fire.
///
/// The crane's hook is the socket `hook-0`, which the `hearth-pot` rule hangs a cauldron
/// from, and the mantel's ledge in front of the breast is the surface `mantel`.
fn hearth(id: &str, zone: &ZoneId, top: f64) -> Part {
    let stone = union([
        boxed([-0.80, 0.0, 0.0], [0.80, top, 0.55]),
        rounded([-0.80, 0.0, 0.50], [0.80, 0.10, 0.70], 0.01),
    ])
    .subtract(boxed([-0.45, 0.12, 0.08], [0.45, 0.86, 0.80]));
    // The logs lie low on the dogs, so a pot on the crane clears them.
    let oak = union([
        rounded([-0.86, 0.95, 0.42], [0.86, 1.07, 0.68], 0.012),
        bar_x([-0.32, 0.19, 0.27], 0.06, 0.60),
        bar_x([-0.26, 0.24, 0.41], 0.045, 0.50),
    ]);
    let [hx, hy, hz] = CRANE_HOOK;
    // The post stands in a socket on the hearth floor and a staple under the lintel; the arm
    // runs out from it at the lintel, with a brace under it and an S-hook at its end.
    let crane = union([
        post([-0.40, 0.12, hz], 0.013, 0.735),
        bar_x([-0.40, hy + 0.012, hz], 0.010, 0.40 + hx + 0.02),
        Geometry::cylinder(0.008, 0.30, 8)
            .placed(Pose::at([-0.40, hy - 0.24, hz]).rotated(DQuat::from_rotation_z(-0.92))),
        post([hx, hy, hz], 0.005, 0.012),
    ]);
    Part::builder(id)
        .element(element("breast", stone, "stone_plinth", zone).collision(Collision::Bounds))
        .element(element("mantel_and_logs", oak, "furniture", zone))
        .element(element(
            "embers",
            rounded([-0.30, 0.12, 0.16], [0.30, 0.165, 0.46], 0.01),
            "embers",
            zone,
        ))
        .element(element(
            "coals",
            coal_lumps([0.0, 0.165, 0.31], [0.56, 0.26]),
            "metal",
            zone,
        ))
        .element(element("crane", crane, "metal", zone))
        .element(clutter("tongs", hearth_tongs(), "metal", zone))
        .socket(Socket::new("hook-0", Pose::at(CRANE_HOOK)))
        .socket(Socket::surface(
            "mantel",
            Pose::at([0.0, 1.07, 0.615]),
            SocketSurface::new([1.64, 0.13]).clear(0.6),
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

/// A pair of tongs leaning on the breast beside the opening, their foot on the slab.
fn hearth_tongs() -> Geometry {
    let mut iron = Vec::new();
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
    .subtract(boxed([-0.40, 0.30, 0.45], [-0.10, 0.55, 0.70]));
    let shelf = rounded([-0.68, 1.32, 0.40], [0.68, 1.37, 0.66], 0.006);
    // A lidded stew crock on the plate's left; its right is the surface `top` a kettle is put
    // on.
    let crock = ThingRequest::seeded(11)
        .with_param("form", Value::Choice("crock".into()))
        .with_param("size", Value::Float(0.1))
        .with_param("girth", Value::Float(1.0))
        .with_param("glaze", Value::Choice("upper".into()))
        .with_state("lid", "on");
    let depth = family("village:crock").footprint(&crock)[2];
    let mut part = Part::builder(id);
    if let Ok(pot) = made("village:crock", &crock, [-0.24, 0.84, 0.36 - depth * 0.5]) {
        for element in pot.elements {
            part = part.element(element);
        }
    }
    part.element(element("breast", stone, "stone_plinth", zone).collision(Collision::Bounds))
        .element(element("stove", iron, "metal", zone).collision(Collision::Bounds))
        .element(element("shelf", shelf, "furniture", zone))
        .element(element(
            "fire",
            boxed([-0.39, 0.301, 0.451], [-0.11, 0.54, 0.465]).union(rounded(
                [-0.39, 0.301, 0.451],
                [-0.11, 0.325, 0.58],
                0.005,
            )),
            "embers",
            zone,
        ))
        .element(element(
            "coals",
            coal_lumps([-0.25, 0.325, 0.515], [0.24, 0.10]),
            "metal",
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
        .socket(Socket::surface(
            "top",
            Pose::at([0.25, 0.84, 0.38]),
            SocketSurface::new([0.50, 0.50]).clear(0.46),
        ))
        // The shelf over the alcove, the kitchen's mantel.
        .socket(Socket::surface(
            "shelf",
            Pose::at([0.0, 1.37, 0.555]),
            SocketSurface::new([1.30, 0.18]).clear(0.45),
        ))
        .build()
        .expect("the range is valid")
}

/// A kitchen dresser: a cupboard base, a rack of two shelves and plates on them. The rack's
/// shelves are surfaces `shelf-0` and `shelf-1`, and the worktop in front of the rack is the
/// surface `counter`.
fn dresser(id: &str, zone: &ZoneId) -> Part {
    let mut wood = vec![
        // The cupboard on its plinth, under a worktop that oversails it.
        rounded([-0.69, 0.0, 0.0], [0.69, 0.07, 0.475], 0.008),
        rounded([-0.685, 0.06, 0.0], [0.685, 0.82, 0.485], 0.008),
        eased([-0.70, 0.812, 0.0], [0.70, 0.85, 0.50], 0.01),
        boxed([-0.66, 0.85, 0.0], [0.66, 1.97, 0.03]),
        rounded([-0.66, 0.84, 0.0], [-0.62, 1.975, 0.26], 0.006),
        rounded([0.62, 0.84, 0.0], [0.66, 1.975, 0.26], 0.006),
        rounded([-0.625, 1.25, 0.02], [0.625, 1.275, 0.255], 0.004),
        rounded([-0.625, 1.62, 0.02], [0.625, 1.645, 0.255], 0.004),
        rounded([-0.70, 1.96, -0.0], [0.70, 2.00, 0.29], 0.012),
    ];
    for (x0, x1) in [(-0.665, -0.004), (0.004, 0.665)] {
        // A door proud of the carcass, its panel sunk with a bevelled margin.
        let door = rounded([x0, 0.10, 0.47], [x1, 0.79, 0.497], 0.006);
        let panel = Geometry::chamfered_cuboid([x1 - x0 - 0.16, 0.53, 0.03], 0.012)
            .placed(Pose::at([x0 + 0.08, 0.18, 0.488]));
        wood.push(door.subtract(panel));
    }
    let wood = union(wood);
    // Plates stood on their rims against the rack's back: turned, a foot ring, a well and a
    // rim, their faces to the room.
    let r = 0.105;
    let plate = Geometry::revolve(
        vec![
            [0.0, 0.0],
            [r * 0.55, 0.0],
            [r * 0.6, 0.004],
            [r * 0.92, 0.014],
            [r, 0.019],
            [r * 0.96, 0.021],
            [r * 0.6, 0.009],
            [0.0, 0.009],
        ],
        24,
    );
    let mut plates = Vec::new();
    for shelf in [1.275, 1.645] {
        for x in [-0.45, -0.17, 0.11, 0.39] {
            plates.push(
                plate.clone().placed(
                    Pose::at([x + 0.04, shelf + 0.112, 0.045])
                        .rotated(DQuat::from_rotation_x(FRAC_PI_2)),
                ),
            );
        }
    }
    let handles = union([
        bar_z([-0.08, 0.55, 0.49], 0.012, 0.03),
        bar_z([0.08, 0.55, 0.49], 0.012, 0.03),
    ]);
    // Each rack shelf in front of its plates is a surface the cups are put on.
    let mut part = Part::builder(id)
        .element(element("cupboard", wood, "furniture", zone).collision(Collision::Bounds))
        .element(element("crockery", union(plates), "ceramic", zone))
        .element(element("handles", handles, "metal", zone));
    for (k, (top, ceiling)) in [(1.275, 1.62), (1.645, 1.97)].into_iter().enumerate() {
        part = part.socket(Socket::surface(
            format!("shelf-{k}"),
            Pose::at([0.0, top, 0.16]),
            SocketSurface::new([1.2, 0.17]).clear(ceiling - top - 0.01),
        ));
    }
    part.socket(Socket::surface(
        "counter",
        Pose::at([0.0, 0.85, 0.385]),
        SocketSurface::new([1.36, 0.21]).clear(0.38),
    ))
    // The cornice's top, where a household keeps what it rarely reaches for.
    .socket(Socket::surface(
        "top",
        Pose::at([0.0, 2.0, 0.145]),
        SocketSurface::new([1.3, 0.25]).clear(0.35),
    ))
    .build()
    .expect("the dresser is valid")
}

/// A worktable: a scrubbed top on four legs with aprons, and stretchers low along its sides,
/// so the floor under it is free between them. Its top is the surface `top`, a board's place,
/// and the floor under it the surface `under`, for baskets and crocks.
fn worktable(id: &str, zone: &ZoneId) -> Part {
    let mut wood = vec![eased([-0.60, 0.80, 0.0], [0.60, 0.85, 0.70], 0.012)];
    for (x, z) in [(-0.55, 0.05), (0.49, 0.05), (-0.55, 0.59), (0.49, 0.59)] {
        wood.push(rounded([x, 0.0, z], [x + 0.06, 0.805, z + 0.06], 0.008));
    }
    // Aprons under the top, set back from the legs' faces, and a low stretcher.
    for z in [0.06, 0.615] {
        wood.push(rounded([-0.52, 0.70, z], [0.52, 0.805, z + 0.025], 0.005));
    }
    for x in [-0.54, 0.515] {
        wood.push(rounded([x, 0.70, 0.08], [x + 0.025, 0.805, 0.62], 0.005));
    }
    for x in [-0.545, 0.495] {
        wood.push(rounded([x, 0.14, 0.11], [x + 0.05, 0.18, 0.59], 0.006));
    }
    Part::builder(id)
        .element(element("table", union(wood), "furniture", zone).collision(Collision::Bounds))
        .socket(Socket::surface(
            "top",
            Pose::at([0.0, 0.85, 0.35]),
            SocketSurface::new([1.14, 0.64]).clear(0.5),
        ))
        .socket(Socket::surface(
            "under",
            Pose::at([0.0, 0.0, 0.35]),
            SocketSurface::new([0.96, 0.44]).clear(0.68),
        ))
        .build()
        .expect("the worktable is valid")
}

/// A turned knob on a door or a drawer front at `at`, standing out toward `+Z`.
fn knob(at: [f64; 3]) -> Geometry {
    Geometry::revolve(
        [
            [0.0, 0.0],
            [0.007, 0.0],
            [0.006, 0.012],
            [0.014, 0.018],
            [0.015, 0.026],
            [0.009, 0.033],
            [0.0, 0.034],
        ],
        12,
    )
    .placed(Pose::at(at).rotated(DQuat::from_rotation_x(FRAC_PI_2)))
}

/// A two-door wardrobe on a plinth: a carcass under a stepped cornice, each door a frame
/// round a fielded panel, standing proud of the carcass with a shadow line between them.
fn wardrobe(id: &str, zone: &ZoneId) -> Part {
    let mut wood = vec![
        rounded([-0.55, 0.0, 0.0], [0.55, 0.10, 0.58], 0.012),
        rounded([-0.53, 0.09, 0.0], [0.53, 1.90, 0.555], 0.008),
        rounded([-0.545, 1.88, 0.0], [0.545, 1.94, 0.58], 0.014),
        rounded([-0.55, 1.93, 0.0], [0.55, 2.00, 0.60], 0.02),
    ];
    for (x0, x1) in [(-0.515, -0.004), (0.004, 0.515)] {
        // The door, and its panel sunk into it with a bevelled margin.
        let door = rounded([x0, 0.13, 0.54], [x1, 1.86, 0.576], 0.006);
        let panel = Geometry::chamfered_cuboid([x1 - x0 - 0.16, 1.73 - 0.2, 0.03], 0.012)
            .placed(Pose::at([x0 + 0.08, 0.23, 0.567]));
        wood.push(door.subtract(panel));
    }
    let handles = union([knob([-0.035, 1.02, 0.574]), knob([0.035, 1.02, 0.574])]);
    Part::builder(id)
        .element(
            // Its sides and doors are boards stood on end, so the grain runs up them.
            element("carcass", union(wood), "furniture", zone)
                .uv_transform(UvTransform::IDENTITY.rotated(90.0))
                .collision(Collision::Bounds),
        )
        .element(element("handles", handles, "metal", zone))
        .socket(Socket::surface(
            "top",
            Pose::at([0.0, 2.0, 0.30]),
            SocketSurface::new([1.06, 0.56]).clear(0.45),
        ))
        .build()
        .expect("the wardrobe is valid")
}

/// A washstand with a basin; the top beside the basin is the surface `top`, a jug's place.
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
    Part::builder(id)
        .element(element("stand", union(wood), "furniture", zone).collision(Collision::Bounds))
        .element(element("basin", basin, "ceramic", zone))
        .socket(Socket::surface(
            "top",
            Pose::at([0.245, 0.73, 0.25]),
            SocketSurface::new([0.27, 0.46]).clear(0.4),
        ))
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

/// The catalogue's barrel: a `village:barrel` of the barrel size, lidded, centred in the
/// item's 0.60 m square, its staves seamed and its hoops on the bulge; its lid's top is the
/// socket `top` a jug may stand on.
fn barrel(room: &str) -> Result<Part, ValidationError> {
    let request = ThingRequest::seeded(room_seed(room))
        .with_param("size", Value::Choice("barrel".into()))
        .with_param("weathered", Value::Bool(false))
        .with_state("lid", "on");
    let depth = family("village:barrel").footprint(&request)[2];
    made("village:barrel", &request, [0.0, 0.0, (0.60 - depth) * 0.5])
}

/// The catalogue's crates: two `village:crate`s of one size, one on the other and turned a
/// little, exactly the item's 0.80 by 0.70 by 0.60 m.
fn crates(room: &str) -> Result<Part, ValidationError> {
    let request = ThingRequest::seeded(room_seed(room))
        .with_param("width", Value::Float(0.80))
        .with_param("depth", Value::Float(0.60))
        .with_param("height", Value::Float(0.35))
        .with_param("stack", Value::Int(2))
        .with_param("weathered", Value::Bool(false));
    made("village:crate", &request, [0.0; 3])
}

/// A writing desk with a pedestal of drawers and a stool tucked under it.
fn desk(id: &str, zone: &ZoneId) -> Part {
    let mut wood = vec![
        eased([-0.55, 0.72, 0.0], [0.55, 0.76, 0.60], 0.01),
        rounded([0.18, 0.0, 0.02], [0.53, 0.725, 0.572], 0.008),
        rounded([-0.53, 0.0, 0.03], [-0.48, 0.725, 0.08], 0.007),
        rounded([-0.53, 0.0, 0.52], [-0.48, 0.725, 0.57], 0.007),
        // Aprons under the top between the legs and the pedestal.
        rounded([-0.49, 0.62, 0.04], [0.19, 0.725, 0.062], 0.005),
        rounded([-0.49, 0.62, 0.538], [0.19, 0.725, 0.56], 0.005),
        rounded([-0.522, 0.62, 0.07], [-0.5, 0.725, 0.53], 0.005),
    ];
    // Three drawer fronts, proud of the pedestal with a shadow line between them.
    for (y0, y1) in [(0.04, 0.25), (0.262, 0.48), (0.492, 0.70)] {
        wood.push(rounded([0.2, y0, 0.56], [0.51, y1, 0.584], 0.006));
    }
    let wood = union(wood);
    let mut stool = vec![eased([-0.32, 0.42, 0.24], [-0.02, 0.46, 0.54], 0.012)];
    for (x, z) in [(-0.30, 0.26), (-0.07, 0.26), (-0.30, 0.49), (-0.07, 0.49)] {
        stool.push(rounded([x, 0.0, z], [x + 0.03, 0.425, z + 0.03], 0.005));
    }
    for z in [0.27, 0.50] {
        stool.push(rounded([-0.28, 0.2, z], [-0.06, 0.225, z + 0.012], 0.003));
    }
    let knobs = union([0.145, 0.37, 0.595].map(|y| knob([0.355, y, 0.582])));
    // Its top is the surface an open book and a stack are put on.
    Part::builder(id)
        .element(element("desk", wood, "furniture", zone).collision(Collision::Bounds))
        .element(element("stool", union(stool), "furniture", zone))
        .element(element("knobs", knobs, "metal", zone))
        .socket(Socket::surface(
            "top",
            Pose::at([0.0, 0.76, 0.30]),
            SocketSurface::new([1.04, 0.54]),
        ))
        .build()
        .expect("the desk is valid")
}

/// A candle in a `village:candlestick`, its flame in the lamp slot 15 mm over the wick, where
/// the fixtures hang a candle's light.
fn candle(room: &str, zone: &ZoneId) -> Result<Part, ValidationError> {
    let stick = made(
        "village:candlestick",
        &ThingRequest::seeded(room_seed(room)),
        [0.0; 3],
    )?;
    let flame = element(
        "flame",
        Geometry::ball(0.013, 5).placed(Pose::at([0.0, 0.283, 0.06])),
        "lamp",
        zone,
    );
    let mut builder = Part::builder(stick.id.clone()).element(flame);
    for element in stick.elements {
        builder = builder.element(element);
    }
    builder.build()
}
