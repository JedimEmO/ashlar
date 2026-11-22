//! The station's crew, and what they leave in their rooms.
//!
//! Five people keep the station: an engineer, a botanist, a cook, a pilot
//! and a medic. Each is a [`Household`] whose wealth stands for rank. A room
//! is dressed in two passes. The hero pieces go first, by hand, where a
//! person would put them: the bunk along the wall with its head under the
//! viewport, the locker in the corner, the case at the bunk's foot, the mess
//! benches either side of each table, the racks along the stores' walls.
//! Then what that person keeps on and around them goes on the fittings the
//! kit gave the room, the desk's top, the shelf, the counters, the tables
//! and the racks, drawn from the crew member's own seed so two cabins are
//! never dressed alike.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use ashlar::furnish::{FurnishRoom, Furnished};
use ashlar::glam::DQuat;
use ashlar::{Building, Pose, ThingFile};
use ashlar_showcase::parametric;
use ashlar_showcase::scifi::station::structure;
use ashlar_showcase::things::{self, Style, rules};
use ashlar_things::{
    ApplyOptions, Arrangement, ContentRule, Disposition, Dressing, Exposure, Household, Kit,
    Occupation, Placement, SurfaceRequest, ThingRequest, Value, apply_with, by_hand, check,
    dress_contents, on_surface, outside_rooms, overlaps, walkable,
};

/// The five occupations a station's crew draws from, with the rank and
/// tidiness each ranges over.
pub const CREW: [Occupation; 5] = [
    Occupation {
        id: "engineer",
        weight: 1.0,
        wealth: [0.45, 0.65],
        tidiness: [0.2, 0.4],
    },
    Occupation {
        id: "botanist",
        weight: 1.0,
        wealth: [0.3, 0.5],
        tidiness: [0.6, 0.8],
    },
    Occupation {
        id: "cook",
        weight: 1.0,
        wealth: [0.25, 0.45],
        tidiness: [0.7, 0.9],
    },
    Occupation {
        id: "pilot",
        weight: 1.0,
        wealth: [0.7, 0.9],
        tidiness: [0.8, 1.0],
    },
    Occupation {
        id: "medic",
        weight: 1.0,
        wealth: [0.5, 0.7],
        tidiness: [0.7, 0.9],
    },
];

/// The walker every station room is held walkable by.
pub const WALKER: [f64; 2] = parametric::WALKER;

/// The engineer: cabin-1, rank 0.55 and tidiness 0.3.
fn engineer() -> Household {
    Household::new("engineer", 0.55, 0.3, 0x5354_4154_494f_4e01)
}

/// The hab's crew by room: the engineer in cabin-1 and keeping the stores,
/// the botanist in cabin-2 (rank 0.4, tidiness 0.7), and the cook (rank
/// 0.35, tidiness 0.8) in the galley and the mess.
#[must_use]
pub fn hab_crew() -> Vec<(String, Household)> {
    let botanist = Household::new("botanist", 0.4, 0.7, 0x5354_4154_494f_4e02);
    let cook = Household::new("cook", 0.35, 0.8, 0x5354_4154_494f_4e03);
    vec![
        ("cabin-1".to_owned(), engineer()),
        ("cabin-2".to_owned(), botanist),
        ("stores".to_owned(), engineer()),
        ("galley".to_owned(), cook.clone()),
        ("mess".to_owned(), cook),
    ]
}

/// What a section's dressing hands back.
#[derive(Clone, Debug)]
pub struct Dressed {
    /// Every placement, before it was merged or made loose.
    pub placements: Vec<Placement>,
    /// The loose things' files.
    pub things: Vec<ThingFile>,
    /// The section with its merged things and its loose ones by reference.
    pub building: Building,
}

/// Where a bunk's foot stands along its cabin's wall: its south end.
const BUNK_FOOT: f64 = 4.17 - 1.025;

/// The cabins' south wall face.
const CABIN_SOUTH: f64 = 1.2 + 0.075;

/// The cabins' and the stores' north wall face.
const NORTH: f64 = 5.2;

/// How a thing put down by hand is fitted to its size once the kit knows it.
#[derive(Clone, Copy)]
enum Fit {
    /// Stands where the table puts it.
    As,
    /// Its middle moved along `Z` so its width ends `gap` past `face` on
    /// the side of `sign`.
    AlongZ(f64, f64),
    /// Its middle moved along `X` so its width ends `gap` past `face` on
    /// the side of `sign`.
    AlongX(f64, f64),
}

/// A thing put down by hand.
struct Put {
    id: &'static str,
    role: &'static str,
    room: &'static str,
    at: [f64; 3],
    yaw: f64,
    params: &'static [(&'static str, Value)],
    states: &'static [(&'static str, &'static str)],
    fit: Fit,
    /// The thing it is lifted onto, which stands under it.
    on: Option<&'static str>,
}

/// A thing's seed from its id, so adding a thing to a table moves no other.
fn seed_of(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The id of the family playing `role` in `kit`.
fn family_of(kit: &Kit, role: &str) -> Result<String> {
    kit.get(role)
        .map(|family| family.id().to_owned())
        .with_context(|| format!("the station's kit plays no {role}"))
}

impl Put {
    /// A thing of `role` in `room` at `at`, turned `yaw` degrees, with its
    /// parameters drawn and its states the family's defaults.
    const fn new(
        id: &'static str,
        role: &'static str,
        room: &'static str,
        at: [f64; 3],
        yaw: f64,
    ) -> Self {
        Self {
            id,
            role,
            room,
            at,
            yaw,
            params: &[],
            states: &[],
            fit: Fit::As,
            on: None,
        }
    }

    /// The same, with `params` set.
    const fn params(self, params: &'static [(&'static str, Value)]) -> Self {
        Self { params, ..self }
    }

    /// The same, with `states` set.
    const fn states(self, states: &'static [(&'static str, &'static str)]) -> Self {
        Self { states, ..self }
    }

    /// The same, fitted by `fit`.
    const fn fit(self, fit: Fit) -> Self {
        Self { fit, ..self }
    }

    /// The same, lifted onto the thing `lower` names.
    const fn on(self, lower: &'static str) -> Self {
        Self {
            on: Some(lower),
            ..self
        }
    }
}

/// A placement of the family playing `role` in `kit`.
fn put(kit: &Kit, thing: &Put, seed: u64) -> Result<Placement> {
    let family = family_of(kit, thing.role)?;
    let mut request = ThingRequest::seeded(seed);
    for (name, value) in thing.params {
        request.params.insert((*name).into(), value.clone());
    }
    for (name, value) in thing.states {
        request.state.insert((*name).into(), (*value).into());
    }
    let pose = Pose::at(thing.at).rotated(DQuat::from_rotation_y(thing.yaw.to_radians()));
    Ok(by_hand(thing.id, &family, request, pose, Some(thing.room)))
}

/// A service panel's size.
const PANEL: &[(&str, Value)] = &[("width", Value::Float(0.9)), ("height", Value::Float(1.2))];
/// A family photo's size and painting, in a dark frame.
const PHOTO: &[(&str, Value)] = &[
    ("width", Value::Float(0.25)),
    ("height", Value::Float(0.2)),
    ("cell", Value::Int(5)),
];
/// The smallest crate.
const SMALL: &[(&str, Value)] = &[("size", Value::Float(0.0))];
/// A two-bay locker, shut.
const TWO_BAYS: &[(&str, Value)] = &[("bays", Value::Int(2))];
/// A four-bay locker.
const FOUR_BAYS: &[(&str, Value)] = &[("bays", Value::Int(4))];
/// A mess bench seat, 1.6 m long; [`hand_things`] makes it a bench.
const BENCH: &[(&str, Value)] = &[("length", Value::Float(1.6))];
/// Doors shut.
const SHUT: &[(&str, &str)] = &[("doors", "shut")];

/// The engineer's cabin and the corridor, as wave 1 dressed them.
fn engineer_table() -> Vec<Put> {
    let east = super::hab::CABINS[0].east;
    vec![
        // Along the west wall, its head to the north under the viewport and
        // its foot by the case: turned to face the room, the bunk's head is
        // on its left.
        Put::new("cabin-1/bunk", "bed", "cabin-1", [0.0, 0.0, 4.17], 90.0)
            .params(&[("drawers", Value::Int(2))])
            .states(&[("bedding", "slept-in"), ("head", "left")]),
        // A photo from home on the rib by the desk, where she sees it as she
        // works.
        Put::new(
            "cabin-1/photo",
            "picture",
            "cabin-1",
            [east - structure::PILASTER, 1.12, 2.4],
            -90.0,
        )
        .params(PHOTO),
        Put::new(
            "cabin-1/locker",
            "locker",
            "cabin-1",
            [3.2, 0.0, NORTH],
            180.0,
        )
        .params(TWO_BAYS)
        .states(SHUT)
        .fit(Fit::AlongX(east, -1.0)),
        Put::new("cabin-1/case", "chest", "cabin-1", [0.0, 0.0, 2.84], 90.0)
            .fit(Fit::AlongZ(BUNK_FOOT, -1.0)),
        Put::new(
            "cabin-1/panel",
            "service-panel",
            "cabin-1",
            [0.0, 0.42, 1.775],
            90.0,
        )
        .params(PANEL),
        // A stack of crates in the south-east corner, the second on the first.
        Put::new(
            "cabin-1/crate-1",
            "crate",
            "cabin-1",
            [east - 0.012, 0.0, 1.62],
            -90.0,
        )
        .fit(Fit::AlongZ(CABIN_SOUTH, 1.0)),
        Put::new(
            "cabin-1/crate-2",
            "crate",
            "cabin-1",
            [east - 0.07, 0.0, 1.62],
            -94.0,
        )
        .fit(Fit::AlongZ(CABIN_SOUTH, 1.0))
        .on("cabin-1/crate-1"),
        // Under her bag on the hooks, between the desk and the locker.
        Put::new(
            "cabin-1/crate-3",
            "crate",
            "cabin-1",
            [east - 0.012, 0.0, 4.2],
            -90.0,
        )
        .params(SMALL),
        // In front of the last rib, clear of the stores' door and of the
        // bulkhead's approach; the second case stands on the first.
        Put::new(
            "corridor/case-1",
            "chest",
            "corridor",
            [11.92, 0.0, 0.995],
            180.0,
        ),
        Put::new(
            "corridor/case-2",
            "chest",
            "corridor",
            [11.94, 0.0, 0.985],
            184.0,
        )
        .on("corridor/case-1"),
        Put::new(
            "corridor/panel",
            "service-panel",
            "corridor",
            [super::hab::PANEL_X, 1.0, -1.125],
            0.0,
        )
        .params(PANEL),
    ]
}

/// The botanist's cabin, the engineer's mirror: the bunk on the east wall
/// with its head under the viewport, the locker in the north-west corner, a
/// planter under the viewport, a case at the bunk's foot and crates by the
/// door.
fn botanist_table() -> Vec<Put> {
    let [_, cabin] = &super::hab::CABINS;
    let (west, east) = (cabin.west, cabin.east);
    vec![
        Put::new("cabin-2/bunk", "bed", "cabin-2", [east, 0.0, 4.17], -90.0)
            .params(&[("drawers", Value::Int(2))])
            .states(&[("bedding", "made")]),
        Put::new(
            "cabin-2/photo",
            "picture",
            "cabin-2",
            [west + structure::PILASTER, 1.15, 2.4],
            90.0,
        )
        .params(&[
            ("width", Value::Float(0.3)),
            ("height", Value::Float(0.22)),
            ("cell", Value::Int(2)),
        ]),
        Put::new(
            "cabin-2/locker",
            "locker",
            "cabin-2",
            [4.1, 0.0, NORTH],
            180.0,
        )
        .params(TWO_BAYS)
        .states(SHUT)
        .fit(Fit::AlongX(west, 1.0)),
        Put::new(
            "cabin-2/planter",
            "hydro-tray",
            "cabin-2",
            [5.26, 0.0, NORTH - 0.02],
            180.0,
        ),
        Put::new("cabin-2/case", "chest", "cabin-2", [east, 0.0, 2.84], -90.0)
            .fit(Fit::AlongZ(BUNK_FOOT, -1.0)),
        Put::new(
            "cabin-2/panel",
            "service-panel",
            "cabin-2",
            [east, 0.42, 1.775],
            -90.0,
        )
        .params(PANEL),
        Put::new(
            "cabin-2/crate-3",
            "crate",
            "cabin-2",
            [west + 0.012, 0.0, 4.15],
            88.0,
        )
        .params(SMALL),
        Put::new(
            "cabin-2/crate-1",
            "crate",
            "cabin-2",
            [west + 0.012, 0.0, 1.62],
            90.0,
        )
        .params(SMALL)
        .fit(Fit::AlongZ(CABIN_SOUTH, 1.0)),
        Put::new(
            "cabin-2/crate-2",
            "crate",
            "cabin-2",
            [west + 0.04, 0.0, 1.63],
            87.0,
        )
        .params(SMALL)
        .fit(Fit::AlongZ(CABIN_SOUTH, 1.0))
        .on("cabin-2/crate-1"),
    ]
}

/// The head: a case of spare towels and a crate of supplies on the east
/// wall either side of the wash unit, and a service panel by the door.
fn head_table() -> Vec<Put> {
    let (west, east) = (7.2 + 0.075, 9.6 - 0.075);
    vec![
        Put::new("head/case", "chest", "head", [east, 0.0, 2.2], -90.0),
        Put::new(
            "head/crate",
            "crate",
            "head",
            [east - 0.012, 0.0, 4.75],
            -90.0,
        )
        .params(SMALL),
        Put::new(
            "head/panel",
            "service-panel",
            "head",
            [west, 0.42, 1.95],
            90.0,
        )
        .params(PANEL),
    ]
}

/// The stores: two racks on the north wall and one on the east, a stack of
/// crates by the door, cases under the tool board and a crate by the
/// bulkhead's housing. What the racks hold is dressed by rule.
fn stores_table() -> Vec<Put> {
    let west = super::hab::STORES_WEST;
    vec![
        Put::new(
            "stores/rack-1",
            "rack",
            "stores",
            [10.72, 0.0, NORTH],
            180.0,
        ),
        Put::new("stores/rack-2", "rack", "stores", [12.6, 0.0, NORTH], 180.0),
        Put::new("stores/rack-3", "rack", "stores", [14.0, 0.0, 3.0], -90.0),
        Put::new(
            "stores/crate-1",
            "crate",
            "stores",
            [west + 0.012, 0.0, 1.75],
            90.0,
        )
        .params(SMALL),
        Put::new(
            "stores/crate-2",
            "crate",
            "stores",
            [west + 0.03, 0.0, 1.76],
            93.0,
        )
        .params(SMALL)
        .on("stores/crate-1"),
        Put::new("stores/case-1", "chest", "stores", [west, 0.0, 4.3], 90.0)
            .fit(Fit::AlongZ(NORTH - 0.6, -1.0)),
        Put::new(
            "stores/case-2",
            "chest",
            "stores",
            [west + 0.01, 0.0, 4.28],
            88.0,
        )
        .fit(Fit::AlongZ(NORTH - 0.6, -1.0))
        .on("stores/case-1"),
        Put::new(
            "stores/crate-3",
            "crate",
            "stores",
            [13.1, 0.0, CABIN_SOUTH + 0.02],
            0.0,
        )
        .params(SMALL),
    ]
}

/// The galley: the cook's menu on a terminal by the door, a service panel,
/// a case and a stack of crates of stores, and a mug and a tray left at the
/// dispenser.
fn galley_table() -> Vec<Put> {
    let north = -1.2 - 0.075;
    let west = 8.4 + 0.075;
    let dispenser = super::hab::DISPENSER_Z;
    let top = ashlar_showcase::scifi::station::galley::COUNTER[0];
    vec![
        Put::new(
            "console-galley-1",
            "terminal",
            "galley",
            [12.2, 1.25, north],
            180.0,
        ),
        Put::new(
            "galley/panel",
            "service-panel",
            "galley",
            [13.25, 0.42, north],
            180.0,
        )
        .params(PANEL),
        Put::new("galley/case", "chest", "galley", [11.72, 0.0, north], 180.0),
        Put::new(
            "galley/crate-1",
            "crate",
            "galley",
            [west + 0.012, 0.0, -1.85],
            90.0,
        )
        .params(SMALL),
        Put::new(
            "galley/crate-2",
            "crate",
            "galley",
            [west + 0.03, 0.0, -1.86],
            92.0,
        )
        .params(SMALL)
        .on("galley/crate-1"),
        // Under the dispenser's nozzle, on its drip grating.
        Put::new(
            "galley/mug",
            "cup",
            "galley",
            [13.78, top + 0.075, dispenser - 0.3],
            -90.0,
        ),
        Put::new(
            "galley/tray",
            "plate",
            "galley",
            [13.9, top, dispenser + 0.22],
            -80.0,
        ),
    ]
}

/// The mess: a bench either side of each table, a planter between the
/// tables, lockers on the north wall west of the arch, on the west wall and
/// on the east wall by the pass, crates and cases in the south-east corner
/// and a service panel under the pass.
fn mess_table() -> Vec<Put> {
    const IDS: [[&str; 2]; 2] = [
        ["mess/bench-1", "mess/bench-2"],
        ["mess/bench-3", "mess/bench-4"],
    ];
    let north = -1.2 - 0.075;
    let mut out = Vec::new();
    for ([x, z], [west, east]) in super::hab::MESS_TABLES.into_iter().zip(IDS) {
        let half = ashlar_showcase::scifi::station::galley::TABLE[1] * 0.5;
        let deep = ashlar_showcase::things::scifi_seat::BENCH[1];
        out.push(
            Put::new(
                west,
                "seat",
                "mess",
                [x - half - deep + 0.03, 0.0, z - 0.06],
                90.0,
            )
            .params(BENCH),
        );
        out.push(
            Put::new(
                east,
                "seat",
                "mess",
                [x + half + deep - 0.03, 0.0, z - 0.06],
                -90.0,
            )
            .params(BENCH),
        );
    }
    out.extend([
        Put::new("mess/locker-1", "locker", "mess", [1.15, 0.0, north], 180.0)
            .params(FOUR_BAYS)
            .states(SHUT),
        Put::new(
            "mess/locker-2",
            "locker",
            "mess",
            [8.4 - 0.075, 0.0, -1.9],
            -90.0,
        )
        .params(TWO_BAYS)
        .states(SHUT),
        Put::new("mess/locker-3", "locker", "mess", [0.0, 0.0, -2.35], 90.0)
            .params(TWO_BAYS)
            .states(SHUT),
        // Salad greens between the tables, under the panel's light.
        Put::new("mess/planter", "hydro-tray", "mess", [3.8, 0.0, -7.18], 0.0),
        Put::new(
            "mess/crate-1",
            "crate",
            "mess",
            [8.4 - 0.012, 0.0, -6.8],
            -90.0,
        )
        .params(SMALL),
        Put::new(
            "mess/crate-2",
            "crate",
            "mess",
            [8.4 - 0.03, 0.0, -6.79],
            -93.0,
        )
        .params(SMALL)
        .on("mess/crate-1"),
        Put::new("mess/case-1", "chest", "mess", [7.2, 0.0, -7.2], 0.0),
        Put::new("mess/case-2", "chest", "mess", [7.21, 0.0, -7.175], 3.0).on("mess/case-1"),
        Put::new(
            "mess/panel",
            "service-panel",
            "mess",
            [8.4 - 0.075, 0.42, -4.65],
            -90.0,
        )
        .params(PANEL),
    ]);
    out
}

/// Every thing the hab's rooms are given by hand, where each first stands.
fn hand_table() -> Vec<Put> {
    let mut out = engineer_table();
    out.extend(botanist_table());
    out.extend(head_table());
    out.extend(stores_table());
    out.extend(galley_table());
    out.extend(mess_table());
    out
}

/// A footprint of `placement`'s family, or `fallback` when the kit has none.
fn footprint(kit: &Kit, placement: &Placement, fallback: [f64; 3]) -> [f64; 3] {
    kit.get(&placement.family)
        .map_or(fallback, |family| family.footprint(&placement.request))
}

/// Fit the hand things to their sizes, in table order, so a thing lifted
/// onto another is lifted after the one under it is fitted. A thing in a
/// stack keeps where the table puts it across, turned a hand's width off
/// the one under it.
fn fitted(kit: &Kit, table: &[Put], out: &mut [Placement]) {
    for (k, put) in table.iter().enumerate() {
        let [width, _, _] = footprint(kit, &out[k], [0.5, 0.4, 0.5]);
        match put.fit {
            Fit::As => {}
            Fit::AlongZ(face, sign) => {
                out[k].pose.translation.z = face + sign * (0.03 + width * 0.5);
            }
            Fit::AlongX(face, sign) => {
                out[k].pose.translation.x = face + sign * (0.005 + width * 0.5);
            }
        }
        if let Some(lower) = put.on
            && let Some(below) = out.iter().position(|p| p.id.as_str() == lower)
        {
            let height = footprint(kit, &out[below], [0.4, 0.4, 0.4])[1];
            out[k].pose.translation.y = out[below].pose.translation.y + height;
        }
    }
}

/// Every thing the hab's rooms are given by hand, fitted.
fn hand_things(kit: &Kit) -> Result<Vec<Placement>> {
    let table = hand_table();
    let mut out: Vec<Placement> = table
        .iter()
        .map(|thing| put(kit, thing, seed_of(thing.id)))
        .collect::<Result<_>>()?;
    for placement in &mut out {
        let params = &mut placement.request.params;
        match placement.family.as_str() {
            "scifi:bunk" => {
                params.insert("shell".into(), Value::Choice("open".into()));
            }
            "village:picture" => {
                params.insert("frame".into(), Value::Choice("dark".into()));
            }
            "scifi:seat" => {
                params.insert("form".into(), Value::Choice("bench".into()));
            }
            "scifi:terminal" => {
                params.insert("mount".into(), Value::Choice("wall".into()));
            }
            // A case put down by hand is the one size, so it fits where the
            // table puts it whichever of its looks it is drawn in.
            "scifi:cargo-case" => {
                for (name, value) in [("width", 0.7), ("depth", 0.45), ("height", 0.38)] {
                    params.entry(name.into()).or_insert(Value::Float(value));
                }
            }
            _ => {}
        }
    }
    // Folded to the looks the hab cooks before they are fitted, so each is
    // fitted at the size it is drawn at.
    for placement in &mut out {
        if placement.family != "village:picture" && is_loose(placement, kit) {
            placement.request.seed %= LOOKS;
        }
    }
    fitted(kit, &table, &mut out);
    Ok(out)
}

/// Where a socket of an instance of `building` stands, building frame.
fn socket_pose(building: &Building, instance: &str, socket: &str) -> Result<Pose> {
    let placed = building
        .instance(instance)
        .with_context(|| format!("no instance {instance}"))?;
    let part = building
        .part(&placed.part)
        .with_context(|| format!("no part {}", placed.part))?;
    let found = part
        .sockets
        .iter()
        .find(|s| s.id == socket)
        .with_context(|| format!("{} has no socket {socket}", placed.part))?;
    Ok(placed.pose.compose(found.pose))
}

/// Roles and weights, owned.
fn roles(list: &[(&str, f64)]) -> Vec<(String, f64)> {
    list.iter().map(|(r, w)| ((*r).to_owned(), *w)).collect()
}

/// Things `household` keeps on the `top` of the kit instance `host`, as
/// `id`, spread by `arrangement`.
fn on_top(
    shell: &Building,
    kit: &Kit,
    household: &Household,
    host: &str,
    id: &str,
    arrangement: Arrangement,
) -> Result<Vec<Placement>> {
    Ok(on_surface(
        shell,
        &SurfaceRequest {
            id: id.into(),
            host: host.into(),
            socket: "top".into(),
            arrangement,
            tidiness: household.tidiness,
            seed: household.seed ^ seed_of(id),
        },
        kit,
    )?)
}

/// What a cabin's occupant keeps on the desk and the shelf: on the desk a
/// mug, a slate or two, cartridges, a spork and a tray, the engineer's
/// heavier on cartridges and the botanist's on trays of seedlings; on the
/// shelf a row of cartridges, which are the botanist's seed packs, and a
/// plant in a tray at the row's free end.
fn cabin_things(
    shell: &Building,
    kit: &Kit,
    cabin: &str,
    occupant: &Household,
) -> Result<Vec<Placement>> {
    let botanist = occupant.occupation == "botanist";
    let desk = if botanist {
        roles(&[
            ("cup", 1.0),
            ("book", 0.8),
            ("shelf-item", 1.6),
            ("plate", 1.4),
        ])
    } else {
        roles(&[
            ("cup", 1.0),
            ("book", 1.2),
            ("shelf-item", 2.0),
            ("spoon", 0.6),
            ("plate", 0.8),
        ])
    };
    let mut out = on_top(
        shell,
        kit,
        occupant,
        &format!("desk-{cabin}"),
        &format!("{cabin}/desk"),
        Arrangement::Scatter {
            roles: desk,
            count: [5, 7],
            spacing: 0.13,
        },
    )?;
    out.extend(on_top(
        shell,
        kit,
        occupant,
        &format!("shelf-{cabin}"),
        &format!("{cabin}/shelf"),
        Arrangement::Row {
            role: "shelf-item".into(),
            fill: if botanist { [0.38, 0.46] } else { [0.3, 0.38] },
            gap: [0.004, 0.02],
            lean: 0.5,
            lying: 0.3,
        },
    )?);
    // The row stands from one end; a plant in a tray takes the other.
    let ledge = socket_pose(shell, &format!("shelf-{cabin}"), "top")?;
    let planter = family_of(kit, "hydro-tray")?;
    let request = ThingRequest::seeded(occupant.seed ^ 3);
    let [width, _, depth] = kit
        .get(&planter)
        .map_or([0.3, 0.1, 0.2], |f| f.footprint(&request));
    let free = ashlar_showcase::scifi::station::cabin::SHELF[0] * 0.5 - 0.03;
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    let row = format!("{cabin}/shelf");
    for placement in out.iter().filter(|p| p.id.as_str().contains(&row)) {
        let reach = kit
            .get(&placement.family)
            .map_or(0.03, |f| f.footprint(&placement.request)[0] * 0.5);
        let x = (ledge.rotation.inverse() * (placement.pose.translation - ledge.translation)).x;
        low = low.min(x - reach);
        high = high.max(x + reach);
    }
    let end = if free - high >= width + 0.01 {
        Some(free - width * 0.5)
    } else if low + free >= width + 0.01 {
        Some(width * 0.5 - free)
    } else {
        None
    };
    if let Some(x) = end {
        let at = ledge.compose(Pose::at([x, 0.0, -depth * 0.5]));
        out.push(by_hand(
            &format!("{cabin}/plant"),
            &planter,
            request,
            at,
            Some(cabin),
        ));
    }
    Ok(out)
}

/// What the cook leaves out: trays, mugs and sporks along the galley's
/// counter and on both mess tables, mugs and trays stacked to hand on the
/// mess's sideboard, and slates on the counter under the wall screen.
fn service_things(shell: &Building, kit: &Kit, cook: &Household) -> Result<Vec<Placement>> {
    let meal = roles(&[("plate", 1.2), ("cup", 1.0), ("spoon", 0.6)]);
    let mut out = on_top(
        shell,
        kit,
        cook,
        "counter-galley-1",
        "galley/counter",
        Arrangement::Scatter {
            roles: meal.clone(),
            count: [4, 6],
            spacing: 0.18,
        },
    )?;
    // Trays set out on the pass for the mess to take.
    out.extend(on_top(
        shell,
        kit,
        cook,
        "counter-galley-3",
        "galley/pass",
        Arrangement::Scatter {
            roles: roles(&[("plate", 1.6), ("cup", 1.0)]),
            count: [4, 6],
            spacing: 0.2,
        },
    )?);
    for k in 1..=2 {
        out.extend(on_top(
            shell,
            kit,
            cook,
            &format!("table-mess-{k}"),
            &format!("mess/table-{k}"),
            Arrangement::Scatter {
                roles: meal.clone(),
                count: [4, 7],
                spacing: 0.2,
            },
        )?);
    }
    out.extend(on_top(
        shell,
        kit,
        cook,
        "counter-mess-1",
        "mess/sideboard",
        Arrangement::Scatter {
            roles: roles(&[("cup", 1.4), ("plate", 1.0)]),
            count: [4, 6],
            spacing: 0.16,
        },
    )?);
    out.extend(on_top(
        shell,
        kit,
        cook,
        "counter-mess-2",
        "mess/counter",
        Arrangement::Scatter {
            roles: roles(&[("book", 1.0), ("cup", 0.8), ("shelf-item", 0.6)]),
            count: [3, 5],
            spacing: 0.16,
        },
    )?);
    Ok(out)
}

/// The stores' racks, stocked with cases and crates, one layer a shelf,
/// and the odd mug, slate or cartridge left in the gaps.
fn rack_stock(racks: &[Placement], kit: &Kit, keeper: &Household) -> Result<Vec<Placement>> {
    let rules = [
        ContentRule {
            id: "stock".into(),
            kind: "rack".into(),
            socket: "shelf-".into(),
            rooms: Vec::new(),
            arrangement: Arrangement::Pile {
                roles: roles(&[("chest", 2.0), ("crate", 1.0)]),
                count: [2, 4],
                layers: 1,
                support: 0.8,
                gap: [0.02, 0.06],
            },
            chance: 1.0,
        },
        ContentRule {
            id: "odds".into(),
            kind: "rack".into(),
            socket: "shelf-".into(),
            rooms: Vec::new(),
            arrangement: Arrangement::Scatter {
                roles: roles(&[("cup", 1.0), ("book", 1.0), ("shelf-item", 1.0)]),
                count: [1, 3],
                spacing: 0.12,
            },
            chance: 0.7,
        },
    ];
    Ok(dress_contents(
        racks,
        &rules,
        kit,
        &Dressing {
            density: 1.0,
            tidiness: keeper.tidiness,
            seed: keeper.seed ^ 0x5354_4f52,
        },
    )?)
}

/// `building`'s parts, for the walk check's furniture heights.
fn parts_of(building: &Building) -> Vec<ashlar::Part> {
    building.recipe().parts.clone()
}

/// Hold `placements` to `rooms`: each walkable by [`WALKER`], no two things
/// in each other and none in a wall, every one checked against the kit.
fn held(
    shell: &Building,
    rooms: &[FurnishRoom],
    placements: &[Placement],
    kit: &Kit,
) -> Result<()> {
    let furnished = Furnished {
        rooms: parametric::hand_furnished(shell, rooms),
        parts: parts_of(shell),
        instances: Vec::new(),
    };
    check(placements, kit, shell, &furnished.rooms)?;
    for (room, furnished_room) in rooms.iter().zip(&furnished.rooms) {
        walkable(
            room,
            furnished_room,
            &furnished.parts,
            placements,
            kit,
            WALKER[0],
            WALKER[1],
        )?;
    }
    if let Some((a, b, depth)) = overlaps(placements, kit, parametric::OVERLAP).first() {
        anyhow::bail!("{a} passes {depth:.4} m into {b}");
    }
    if let Some((id, depth)) = outside_rooms(placements, rooms, kit, parametric::INTO_WALL).first()
    {
        anyhow::bail!("{id} passes {depth:.4} m into its room's wall");
    }
    Ok(())
}

/// The station's kit of things: the sci-fi roles, with the photos' frame.
#[must_use]
pub fn kit() -> Kit {
    let mut kit = things::kit(Style::Scifi);
    if kit.get("village:picture").is_none()
        && let Some(picture) = things::families()
            .into_iter()
            .find(|f| f.id() == "village:picture")
    {
        kit = kit.with_shared(picture);
    }
    kit.role("picture", "village:picture")
}

/// How many looks of each loose thing the hab cooks.
const LOOKS: u64 = 2;

/// Whether `placement` is drawn from a file of its own.
fn is_loose(placement: &Placement, kit: &Kit) -> bool {
    let meta = ashlar::ThingMeta {
        kind: kit
            .get(&placement.family)
            .map_or_else(String::new, |family| family.kind().to_owned()),
        ..ashlar::ThingMeta::default()
    };
    hab_disposition(placement, &meta) != Disposition::Merged
}

/// `placements` with every loose thing but a photo made in one of
/// [`LOOKS`] looks. A loose thing is a file a variant, shared by every
/// placement of it, and the station's chunk holds forty files; two looks of
/// a mug or a crate are enough at the distance one is seen from. A thing
/// set down on a surface was spaced at its own size, so one its new look
/// pushes into a neighbour is taken away, and so is anything it carried.
fn few_looks(mut placements: Vec<Placement>, kit: &Kit) -> Vec<Placement> {
    for placement in &mut placements {
        if placement.family != "village:picture" && is_loose(placement, kit) {
            placement.request.seed %= LOOKS;
        }
    }
    loop {
        let crossed = overlaps(&placements, kit, parametric::OVERLAP);
        let Some(gone) = crossed.iter().find_map(|(a, b, _)| {
            [a, b]
                .into_iter()
                .find(|id| placements.iter().any(|p| &p.id == *id && p.host.is_some()))
        }) else {
            return placements;
        };
        let gone = gone.clone();
        placements.retain(|p| p.id != gone && p.host.as_deref() != Some(gone.as_str()));
    }
}

/// The household of `room` in `crew`.
fn of_room<'a>(crew: &'a [(String, Household)], room: &str) -> Result<&'a Household> {
    crew.iter()
        .find(|(id, _)| id == room)
        .map(|(_, household)| household)
        .with_context(|| format!("the hab has no one in {room}"))
}

/// How the hab draws each thing: as [`super::disposition`] says, but a
/// photo stands in its own file. Merged into the section, its painting is
/// read off the atlas in the wrong place and shows a neighbour's edge.
fn hab_disposition(placement: &Placement, meta: &ashlar::ThingMeta) -> Disposition {
    if placement.family == "village:picture" {
        return Disposition::Instanced;
    }
    super::disposition(placement, meta)
}

/// Dress the hab's `shell`: the hero pieces by hand, then what each crew
/// member keeps on the fittings the kit gave their rooms and on the stores'
/// racks, held walkable and apart, then merged or made loose by
/// `hab_disposition`.
///
/// # Errors
///
/// What a family, an arrangement, the checks or the apply refuse.
pub fn dress_hab(
    shell: Building,
    rooms: &[FurnishRoom],
    crew: &[(String, Household)],
) -> Result<Dressed> {
    let kit = kit();
    let mut placements = hand_things(&kit)?;
    for cabin in ["cabin-1", "cabin-2"] {
        placements.extend(cabin_things(&shell, &kit, cabin, of_room(crew, cabin)?)?);
    }
    placements.extend(service_things(&shell, &kit, of_room(crew, "galley")?)?);
    let racks: Vec<Placement> = placements
        .iter()
        .filter(|p| p.family == "scifi:cargo-rack")
        .cloned()
        .collect();
    placements.extend(rack_stock(&racks, &kit, of_room(crew, "stores")?)?);
    let mut placements = few_looks(placements, &kit);
    held(&shell, rooms, &placements, &kit)?;
    let loose = |placement: &Placement, kind: &str| {
        let meta = ashlar::ThingMeta {
            kind: kind.to_owned(),
            ..ashlar::ThingMeta::default()
        };
        hab_disposition(placement, &meta) != Disposition::Merged
    };
    rules::merged_detail(&mut placements, &kit, &|placement, kind| {
        !loose(placement, kind)
    });

    let indoors = Exposure::indoors(super::INDOOR_SKY);
    let exposure = |_: &Placement| indoors.clone();
    let twins = |_: &Placement, _: &ashlar::ThingMeta| Vec::new();
    let applied = apply_with(
        shell,
        &placements,
        &kit,
        rooms,
        &ApplyOptions {
            dir: super::THINGS_DIR,
            exposure: &exposure,
            twins: &twins,
        },
        &hab_disposition,
    )?;
    Ok(Dressed {
        placements,
        things: applied.files,
        building: applied.building,
    })
}

/// The slots the things bind, less the ones the station's kit binds itself.
#[must_use]
pub fn thing_bindings() -> BTreeMap<&'static str, &'static str> {
    let mut out: BTreeMap<&str, &str> = things::bindings().into_iter().collect();
    // The bunk's tube in powder-coated steel, its blanket a striped wool
    // twill and its curtain a grey-blue ripstop, so the bed reads against
    // the cabin's panels.
    out.insert("anodised", "station:tube");
    out.insert("thermal", "station:blanket");
    out.insert("curtain_dark", "station:curtain");
    // The photo's dark frame: no station thing wears weathered wood.
    out.insert("weathered", "station:frame");
    // Lockers, crates, cases and mugs in a chipped enamel: the moulded
    // polymer read as a smooth slab of plastic on a locker's doors.
    out.insert("case", "station:case");
    out
}
