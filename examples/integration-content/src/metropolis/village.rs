//! The metropolis as its people know it: the pavements they walk, the doors,
//! stalls, shelters and corners they go to, and who lives where.
//!
//! The ways are laid from the grid, not by hand. Every block has a ring
//! round its pavement, [`LINE`] in from the kerb, between the lamps at the
//! kerb and the walls; it swings in at each corner, where a billboard's
//! post may stand on the line. Rings are joined across the carriageways at
//! the crossings, corner to corner, on the painted stripes. A block of
//! towers is crossed by its two alleys, the market by a lane either side of
//! its pillar and a way behind each row of stalls for their keepers, and the
//! landmark's forecourt has a node before its door.
//!
//! Behind a lobby is a shop or a bar ([`Tenant`]): the ways go in through
//! the lobby's doors and its arcade, and round the counter's end to where
//! the keeper stands.
//!
//! The places are read from the blocks as built ([`places`]): a door for
//! each tower and tenement from the kit's footprints, and a place for each
//! stall, noodle bar, newsstand, vending machine, tram stop, bench, drain,
//! holo pillar and one lamp a side, standing where the block's recipe put
//! it, if a way comes within [`REACH`] of it. So a change to the kit's
//! furniture moves the people with it.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use ashlar::Pose;
use ashlar::glam::DVec3;
use ashlar_people_life::{ActivityId, Place, Resident, Routine, Spot, Village};
use ashlar_showcase::city::{DistrictBlock, LotKind};

use super::cast::{activities, routines};
use super::{BLOCK, PITCH, ROAD, SIDEWALK};

/// The city's village file, under the game's assets.
pub const VILLAGE_FILE: &str = "metropolis/people/metropolis.village.ron";
/// Seconds of play an hour of the day takes: a day in 24 minutes, as the
/// sky runs it.
pub const SECONDS_PER_HOUR: f32 = 60.0;
/// How far in from the kerb the pavement is walked, metres: past the lamps,
/// which stand 1.2 m in, and short of a vending machine's front at 2.2 m.
pub const LINE: f64 = 1.95;
/// How far in the ring's corners stand, clear of a billboard's post.
pub const CORNER: f64 = 2.3;
/// How far right of a way the city's people keep. A pavement has a
/// shoulder's width to spare, so two who meet pass by stepping round.
pub const KEEP_RIGHT: f32 = 0.0;
/// How far inside a door somebody indoors stands, metres.
pub const INDOORS: f64 = 4.0;

/// What each block is called, `NAMES[j][i]` for block `(i, j)`.
pub const NAMES: [[&str; 3]; 3] = [
    ["Lantern Court", "Cable Row", "Kiln Row"],
    ["the night market", "the Pinnacle", "Glass Row"],
    ["Ash Court", "Signal Row", "Rain Row"],
];

/// The nodes a block's ring has.
pub const RING: u16 = 32;
/// The ring's corners, by their place in it: south-west, south-east,
/// north-east and north-west.
pub const CORNERS: [u16; 4] = [0, 8, 16, 24];
/// The middle of each side: south, east, north and west.
pub const MIDDLES: [u16; 4] = [4, 12, 20, 28];

/// The ring of a block, from its south-west corner anticlockwise, as
/// `[x, z]` from the block's own corner.
#[must_use]
pub fn ring() -> Vec<[f64; 2]> {
    // One side, from the corner it starts at to the last node before the
    // next: how far along, and how far in.
    let side = [
        (CORNER, CORNER),
        (7.2, CORNER),
        (8.2, LINE),
        (12.0, LINE),
        (24.0, LINE),
        (36.0, LINE),
        (39.8, LINE),
        (40.8, CORNER),
    ];
    let mut out = Vec::new();
    for turn in 0..4 {
        for (along, inset) in side {
            out.push(match turn {
                0 => [along, inset],
                1 => [BLOCK - inset, along],
                2 => [BLOCK - along, BLOCK - inset],
                _ => [inset, BLOCK - along],
            });
        }
    }
    out
}

/// World `[x, z]` of block `coords`' own corner.
#[must_use]
pub fn block_corner(coords: [u32; 2]) -> [f64; 2] {
    [
        f64::from(coords[0]) * PITCH + ROAD / 2.0,
        f64::from(coords[1]) * PITCH + ROAD / 2.0,
    ]
}

/// The ways of the district: its nodes, world `[x, z]`, and the pairs
/// walked between.
#[derive(Clone, Debug, Default)]
pub struct Streets {
    /// The nodes.
    pub nodes: Vec<[f64; 2]>,
    /// The ways.
    pub ways: Vec<[u16; 2]>,
    /// For each market stall, by where it stands: the node behind its row
    /// its keeper comes to it by.
    pub behind: Vec<([f64; 2], u16)>,
    /// How many of the nodes, from the first, are the pavements' rings.
    pub rings: usize,
    /// How many, from the first, are on a pavement's line: the rings, and
    /// after them a spur beside each thing that stands at a kerb.
    pub pavement: usize,
    /// The shops and bars on the ground floors, each with the ways into it.
    pub tenants: Vec<Tenant>,
}

/// What a ground floor's tenant is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trade {
    /// A shop of tea, tins and bottles.
    Pantry,
    /// A shop with a counter to eat noodles at.
    Noodles,
    /// A tenement's bar.
    Bar,
}

/// Somewhere to stand in a tenant's room: world `[x, z]`, the way faced,
/// and the node it is come to by.
pub type Standing = ([f64; 2], [f64; 2], u16);

/// A shop or a bar behind a lobby: who keeps it stands behind its counter,
/// come to round the counter's end, and its customers before it.
#[derive(Clone, Debug)]
pub struct Tenant {
    /// The block it is on.
    pub block: [u32; 2],
    /// What it is.
    pub trade: Trade,
    /// Where its keeper stands.
    pub keeper: Standing,
    /// Where its customers stand.
    pub customers: Vec<Standing>,
}

impl Streets {
    /// The node nearest `point`.
    #[must_use]
    pub fn nearest(&self, point: [f64; 2]) -> u16 {
        self.nearest_of(point, self.nodes.len())
    }

    /// The node of a pavement's ring nearest `point`: what stands at a kerb
    /// is come to from the pavement, not from a way inside the lot behind it.
    #[must_use]
    pub fn nearest_on_a_ring(&self, point: [f64; 2]) -> u16 {
        self.nearest_of(point, self.pavement)
    }

    fn nearest_of(&self, point: [f64; 2], among: usize) -> u16 {
        let distance = |node: &[f64; 2]| (node[0] - point[0]).hypot(node[1] - point[1]);
        let at = self
            .nodes
            .iter()
            .take(among)
            .enumerate()
            .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
            .map_or(0, |(at, _)| at);
        u16::try_from(at).unwrap_or(0)
    }
}

/// The first node of block `coords`' ring among `blocks` laid row by row.
fn ring_start(coords: [u32; 2], across: u32) -> u16 {
    u16::try_from(coords[1] * across + coords[0]).unwrap_or(0) * RING
}

/// The ways over `blocks`: every ring, the crossings between neighbours,
/// and what crosses each lot.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "the rings, the crossings, then one arm for each kind of lot"
)]
pub fn streets(blocks: &[DistrictBlock]) -> Streets {
    let across = blocks
        .iter()
        .map(|block| block.coords[0] + 1)
        .max()
        .unwrap_or(0);
    let up = blocks
        .iter()
        .map(|block| block.coords[1] + 1)
        .max()
        .unwrap_or(0);
    let mut streets = Streets::default();
    // The rings first, so a block's ring is where `ring_start` says.
    for j in 0..up {
        for i in 0..across {
            let [x, z] = block_corner([i, j]);
            let start = ring_start([i, j], across);
            for (k, [dx, dz]) in (0..RING).zip(ring()) {
                streets.nodes.push([x + dx, z + dz]);
                streets.ways.push([start + k, start + (k + 1) % RING]);
            }
        }
    }
    streets.rings = streets.nodes.len();
    // What stands at a kerb is come to from the point of the pavement's line
    // beside it: a spur off the ring's nearest node, along the line.
    for block in blocks {
        let [x, z] = block_corner(block.coords);
        let here = usize::from(ring_start(block.coords, across));
        for instance in &block.building.recipe().instances {
            if !KERBSIDE.contains(&instance.part.as_str()) {
                continue;
            }
            let at = instance.pose.transform_point(DVec3::ZERO);
            let (dx, dz) = (at.x - x, at.z - z);
            let sides = [dz, BLOCK - dx, BLOCK - dz, dx];
            let Some((side, inset)) = sides
                .into_iter()
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1))
            else {
                continue;
            };
            // Further in than the pavement is wide it stands in a yard.
            if !(0.0..=SIDEWALK + 0.5).contains(&inset) {
                continue;
            }
            let along = if side % 2 == 0 { dx } else { dz }.clamp(8.2, BLOCK - 8.2);
            let point = match side {
                0 => [x + along, z + LINE],
                1 => [x + BLOCK - LINE, z + along],
                2 => [x + along, z + BLOCK - LINE],
                _ => [x + LINE, z + along],
            };
            let nearest = (here..here + usize::from(RING))
                .min_by(|a, b| {
                    let far = |k: &usize| {
                        (streets.nodes[*k][0] - point[0]).hypot(streets.nodes[*k][1] - point[1])
                    };
                    far(a).total_cmp(&far(b))
                })
                .unwrap_or(here);
            streets.nodes.push(point);
            let spur = u16::try_from(streets.nodes.len() - 1).unwrap_or(0);
            streets
                .ways
                .push([u16::try_from(nearest).unwrap_or(0), spur]);
        }
    }
    streets.pavement = streets.nodes.len();
    let [sw, se, ne, nw] = CORNERS;
    for j in 0..up {
        for i in 0..across {
            let here = ring_start([i, j], across);
            if i + 1 < across {
                let east = ring_start([i + 1, j], across);
                streets
                    .ways
                    .extend([[here + se, east + sw], [here + ne, east + nw]]);
            }
            if j + 1 < up {
                let north = ring_start([i, j + 1], across);
                streets
                    .ways
                    .extend([[here + nw, north + sw], [here + ne, north + se]]);
            }
        }
    }
    let [south, east, north, west] = MIDDLES;
    for block in blocks {
        let [x, z] = block_corner(block.coords);
        let here = ring_start(block.coords, across);
        let half = BLOCK / 2.0;
        let stops = has_tram_stop(block);
        let stalls = stalls(block);
        let nodes = &mut streets.nodes;
        let mut at = |dx: f64, dz: f64| {
            nodes.push([x + dx, z + dz]);
            u16::try_from(nodes.len() - 1).unwrap_or(0)
        };
        match block.kind {
            LotKind::Towers(_) => {
                // The two alleys cross in the middle of the lot, each walked
                // down its middle from a side's middle. A tram shelter's
                // back stands across the mouth of the south one.
                let middle = at(half, half);
                for (side, [dx, dz]) in [
                    (south, [half, 12.0]),
                    (east, [BLOCK - 12.0, half]),
                    (north, [half, BLOCK - 12.0]),
                    (west, [12.0, half]),
                ] {
                    let mouth = at(dx, dz);
                    streets.ways.push([mouth, middle]);
                    if !(side == south && stops) {
                        streets.ways.push([here + side, mouth]);
                    }
                }
            }
            LotKind::Market => {
                // A lane either side of the pillar, between the two rows of
                // stalls, from the west pavement to the east.
                let (in_west, in_east) = (at(8.0, half), at(40.0, half));
                streets
                    .ways
                    .extend([[here + west, in_west], [in_east, here + east]]);
                for lane in [-3.0, 3.0] {
                    let along = [16.0, half, 32.0].map(|dx| at(dx, half + lane));
                    streets.ways.extend([
                        [in_west, along[0]],
                        [along[0], along[1]],
                        [along[1], along[2]],
                        [along[2], in_east],
                    ]);
                }
                // Behind each row, clear of the cases stacked there, a way
                // its keepers come to their counters by.
                for back in [-1.0, 1.0] {
                    let lane = half + back * (7.0 + BEHIND);
                    let mut row: Vec<[f64; 2]> = stalls
                        .iter()
                        .copied()
                        .filter(|stall| (stall[1] - z - half) * back > 0.0)
                        .collect();
                    row.sort_by(|a, b| a[0].total_cmp(&b[0]));
                    let mut last = at(5.0, lane);
                    streets.ways.push([in_west, last]);
                    for stall in row {
                        let node = at(stall[0] - x + KEEPER, lane);
                        streets.ways.push([last, node]);
                        streets.behind.push((stall, node));
                        last = node;
                    }
                    let end = at(43.0, lane);
                    streets.ways.extend([[last, end], [end, in_east]]);
                }
            }
            LotKind::Landmark(_) => {
                // The forecourt, come to from either side of where a tram
                // shelter may stand.
                let forecourt = at(half, 6.5);
                streets
                    .ways
                    .extend([[here + south - 1, forecourt], [here + south + 1, forecourt]]);
            }
            LotKind::Tenements(_) => {}
        }
        tenants(block, &mut streets);
    }
    streets
}

/// The ways into each ground-floor tenant of `block`, read from where the
/// kit stood its till: from the pavement through the lobby's doors, through
/// the arcade into the room, and round the end of the counter.
///
/// A storey's frame has `x` along its front and `z` into the building, from
/// the corner at the front's left as one faces out. The numbers are the
/// kit's own, `city::ground`'s, measured from its till and its aisle shelf,
/// and the walk test holds every way clear of what the kit stands there.
fn tenants(block: &DistrictBlock, streets: &mut Streets) {
    let [bx, bz] = block_corner(block.coords);
    let instances = &block.building.recipe().instances;
    for &(centre, [width, depth], turn) in &block.footprints {
        let front = if turn.abs() < 1e-6 { 1.0 } else { -1.0 };
        // The storey's corner, and its two axes, in the world.
        let origin = [
            bx + SIDEWALK + centre[0] - front * width / 2.0,
            bz + SIDEWALK + centre[1] - front * depth / 2.0,
        ];
        let world = |[sx, sz]: [f64; 2]| [origin[0] + front * sx, origin[1] + front * sz];
        let storey = |at: DVec3| [(at.x - origin[0]) * front, (at.z - origin[1]) * front];
        let within = |[sx, sz]: [f64; 2]| (0.0..width).contains(&sx) && (0.0..depth).contains(&sz);
        let find = |ending: &str| {
            instances
                .iter()
                .filter(|instance| instance.id.ends_with(ending))
                .map(|instance| (storey(instance.pose.transform_point(DVec3::ZERO)), instance))
                .find(|(at, _)| within(*at))
        };
        let door = streets.nearest(world([width / 2.0, -1.0]));
        let mut at = |point: [f64; 2]| {
            streets.nodes.push(world(point));
            u16::try_from(streets.nodes.len() - 1).unwrap_or(0)
        };
        let along = |way: [f64; 2]| [front * way[0], front * way[1]];
        if let (Some((till, _)), Some((shelf, _))) =
            (find("/ground/shop-till"), find("/ground/aisle-shelf"))
        {
            let division = shelf[0] - 2.45;
            let counter = till[0];
            let noodles =
                find("/ground/shop-sign").is_some_and(|(_, sign)| sign.part == "city:noodle-sign");
            let mut nodes = vec![
                at([width / 2.0, 2.48]),
                at([division + 0.6, 2.48]),
                at([division + 1.6, 2.48]),
            ];
            // The keeper goes round the counter's far end, by the way the kit
            // leaves between the stools and the cross aisle.
            nodes.extend([at([counter - 0.9, 6.35]), at([counter + 0.75, 6.35])]);
            let keeper = (world([counter + 0.75, 4.9]), along([-1.0, 0.0]), nodes[4]);
            streets.ways.push([door, nodes[0]]);
            streets
                .ways
                .extend(nodes.windows(2).map(|pair| [pair[0], pair[1]]));
            streets.tenants.push(Tenant {
                block: block.coords,
                trade: if noodles {
                    Trade::Noodles
                } else {
                    Trade::Pantry
                },
                keeper,
                customers: [3.76, 4.58]
                    .map(|z| (world([counter - 1.55, z]), along([1.0, 0.0]), nodes[2]))
                    .to_vec(),
            });
        } else if let Some((till, _)) = find("/ground/bar-till") {
            let division = till[0] - 1.58;
            let back = till[1] + 2.36;
            let nodes = [
                at([width / 2.0, 2.0]),
                at([division + 0.6, 2.0]),
                at([division + 4.7, 2.0]),
                at([division + 4.7, back - 4.3]),
                at([division + 7.4, back - 4.3]),
                at([division + 7.4, back - 1.5]),
            ];
            streets.ways.push([door, nodes[0]]);
            streets
                .ways
                .extend(nodes.windows(2).map(|pair| [pair[0], pair[1]]));
            streets.tenants.push(Tenant {
                block: block.coords,
                trade: Trade::Bar,
                keeper: (
                    world([division + 4.5, back - 1.5]),
                    along([0.0, -1.0]),
                    nodes[5],
                ),
                customers: [4.0, 5.2]
                    .map(|x| {
                        (
                            world([division + x, back - 4.0]),
                            along([0.0, 1.0]),
                            nodes[3],
                        )
                    })
                    .to_vec(),
            });
        }
    }
}

/// How far behind its row of stalls the keepers' way runs, metres from the
/// counters' middle: past the cases stacked behind them.
pub const BEHIND: f64 = 3.6;
/// Where a stall's keeper stands and comes in, metres along the row from
/// the stall's middle: beside the cases, not through them.
pub const KEEPER: f64 = -0.7;
/// How far from the nearest node something on the street may stand and
/// still be a place people go to. Further off it stands in a yard or behind
/// a wall, where no way leads.
pub const REACH: f64 = 4.5;

/// Whether a tram stop stands on `block`: on its south pavement, before the
/// middle of the lot.
fn has_tram_stop(block: &DistrictBlock) -> bool {
    block
        .building
        .recipe()
        .instances
        .iter()
        .any(|instance| instance.part == "city:tram-stop")
}

/// Whether `part` is a market stall of either kind.
fn is_stall(part: &str) -> bool {
    part == "city:stall" || part == "city:noodle-bar"
}

/// World `[x, z]` of each stall on `block`.
fn stalls(block: &DistrictBlock) -> Vec<[f64; 2]> {
    block
        .building
        .recipe()
        .instances
        .iter()
        .filter(|instance| is_stall(&instance.part))
        .map(|instance| {
            let at = instance.pose.transform_point(DVec3::ZERO);
            [at.x, at.z]
        })
        .collect()
}

/// The kit parts that stand at a kerb and are places people go to.
pub const KERBSIDE: [&str; 4] = [
    "city:tram-stop",
    "city:bench",
    "city:newsstand",
    "city:vending",
];

/// How far before a seat a sitter's feet are, metres.
pub const SEAT_REACH: f64 = 0.40;

/// The words for the first twelve of a kind of thing.
const ORDINALS: [&str; 12] = [
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
    "eleventh", "twelfth",
];

/// Names for places: the first of a name is "the stall", and from the
/// second each says which it is, "the second stall".
#[derive(Default)]
struct Names(BTreeMap<String, usize>);

impl Names {
    fn the(&mut self, thing: &str, whereabouts: &str) -> String {
        let count = self.0.entry(format!("{thing} {whereabouts}")).or_insert(0);
        *count += 1;
        match *count {
            1 => format!("the {thing} {whereabouts}"),
            n => format!(
                "the {} {thing} {whereabouts}",
                ORDINALS.get(n - 1).copied().unwrap_or("next")
            ),
        }
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a district a few hundred metres across fits an f32"
)]
fn flat(point: [f64; 2]) -> [f32; 2] {
    [point[0] as f32, point[1] as f32]
}

/// A spot at `(x, z)` of `pose`'s own frame, facing along `(fx, fz)` of it.
fn spot_at(pose: &Pose, [x, z]: [f64; 2], [fx, fz]: [f64; 2], doing: &[&str]) -> Spot {
    let at = pose.transform_point(DVec3::new(x, 0.0, z));
    let to = pose.transform_point(DVec3::new(x + fx, 0.0, z + fz));
    let facing = (to - at).normalize_or_zero();
    Spot::new(flat([at.x, at.z]), flat([facing.x, facing.z]), doing)
}

/// What stands on the street that people go to, by the kit part: what it
/// is called, where they stand in the part's frame and which way they
/// face, and what is done there. A part faces `-Z`.
type Furniture = (
    &'static str,
    &'static str,
    &'static [([f64; 2], [f64; 2], &'static [&'static str])],
);

const FURNITURE: [Furniture; 6] = [
    (
        "city:tram-stop",
        "tram stop",
        &[
            (
                [-1.2, 0.95],
                [0.0, -1.0],
                &["wait", "shelter", "read", "rest"],
            ),
            (
                [0.0, 0.95],
                [0.0, -1.0],
                &["wait", "shelter", "read", "rest"],
            ),
            (
                [1.2, 0.95],
                [0.0, -1.0],
                &["wait", "shelter", "read", "rest"],
            ),
        ],
    ),
    (
        "city:newsstand",
        "newsstand",
        &[
            // The keeper at its front corner, on the pavement's side of it.
            ([1.0, -0.7], [-0.7, -0.2], &["sell", "stretch"]),
            ([-0.4, -1.0], [0.0, 1.0], &["browse"]),
        ],
    ),
    (
        "city:vending",
        "vending machine",
        &[([0.0, -1.05], [0.0, 1.0], &["browse"])],
    ),
    (
        "city:bench",
        "bench",
        &[
            ([-0.45, -0.62], [0.0, -1.0], &["sit"]),
            ([0.45, -0.62], [0.0, -1.0], &["sit"]),
        ],
    ),
    (
        "city:steam-grate",
        "drain",
        &[([0.0, 0.95], [0.0, -1.0], &["mend"])],
    ),
    (
        "city:holo-pillar",
        "holo pillar",
        &[
            ([2.4, 0.0], [-1.0, 0.0], &["chat", "watch", "read", "rest"]),
            ([-2.4, 0.5], [1.0, -0.2], &["chat", "watch", "read", "rest"]),
            ([0.4, 2.5], [-0.2, -1.0], &["chat", "watch", "read", "rest"]),
        ],
    ),
];

/// The places of the district over `streets`, read from `blocks` as built:
/// the doors, then each block's furniture, its corner and, for the
/// landmark, its forecourt.
#[must_use]
#[allow(clippy::too_many_lines, reason = "one arm for each kind of place")]
pub fn places(blocks: &[DistrictBlock], streets: &Streets) -> Vec<Place> {
    let mut names = Names::default();
    let mut places = Vec::new();
    for block in blocks {
        let [i, j] = block.coords;
        let name = NAMES[j as usize % 3][i as usize % 3];
        let on = if name.starts_with("the ") {
            format!("at {name}")
        } else {
            format!("on {name}")
        };
        let [x, z] = block_corner(block.coords);
        // A door for each building, by the kit's footprints.
        for &(centre, [_, depth], turn) in &block.footprints {
            let out = if turn.abs() < 1e-6 { -1.0 } else { 1.0 };
            let door = [
                x + SIDEWALK + centre[0],
                z + SIDEWALK + centre[1] + out * depth / 2.0,
            ];
            let home = matches!(block.kind, LotKind::Tenements(_));
            let inside: &[&str] = if home {
                &["sleep", "eat", "housework"]
            } else {
                &["office"]
            };
            let facing = |way: f64| flat([0.0, way]);
            places.push(Place {
                name: match block.kind {
                    LotKind::Landmark(_) => format!("the door of {name}"),
                    LotKind::Tenements(_) => format!(
                        "the {} door of {name}",
                        if out < 0.0 { "south" } else { "north" }
                    ),
                    _ => names.the("door", &on),
                },
                node: streets.nearest([door[0], door[1] + out * 1.0]),
                spots: vec![
                    Spot::new(
                        flat([door[0], door[1] - out * INDOORS]),
                        facing(-out),
                        inside,
                    ),
                    // Under the canopy, before the leaves and off their line.
                    Spot::new(
                        flat([door[0] + 1.0, door[1] + out * 1.7]),
                        facing(out),
                        &["shelter", "rest", "watch"],
                    ),
                    Spot::new(
                        flat([door[0] - 0.5, door[1] + out * 0.9]),
                        facing(-out),
                        &["deliver"],
                    ),
                ],
                tools: Vec::new(),
            });
        }
        // What stands on the block, where a way comes near it.
        for instance in &block.building.recipe().instances {
            let at = instance.pose.transform_point(DVec3::ZERO);
            // A pillar stands in the open and is come to from any way; the
            // rest stand at a kerb.
            let open = instance.part == "city:holo-pillar" || is_stall(&instance.part);
            let near = |point: [f64; 2]| {
                if open {
                    streets.nearest(point)
                } else {
                    streets.nearest_on_a_ring(point)
                }
            };
            let node = near([at.x, at.z]);
            let [nx, nz] = streets.nodes[usize::from(node)];
            if (nx - at.x).hypot(nz - at.z) > REACH {
                continue;
            }
            // A drain is the kerb's: the steam grates of the alleys are not
            // on anybody's round.
            if instance.part == "city:steam-grate" && !instance.id.starts_with("drain-") {
                continue;
            }
            // Nor one beside a door, whose steps and rail stand between it and
            // the pavement's line.
            if instance.part == "city:steam-grate"
                && block.footprints.iter().any(|&(centre, [_, depth], turn)| {
                    let out = if turn.abs() < 1e-6 { -1.0 } else { 1.0 };
                    let door = [
                        x + SIDEWALK + centre[0],
                        z + SIDEWALK + centre[1] + out * depth / 2.0,
                    ];
                    (door[0] - at.x).hypot(door[1] - at.z) < 6.0
                })
            {
                continue;
            }
            // Nor is a drain a tram shelter stands over.
            if instance.part == "city:steam-grate"
                && block.building.recipe().instances.iter().any(|other| {
                    other.part == "city:tram-stop"
                        && other.pose.transform_point(DVec3::ZERO).distance(at) < 6.0
                })
            {
                continue;
            }
            // Where the kit says people stand or sit at a thing, it is read
            // from the part's sockets: a socket's `+Z` is the way faced, and a
            // seat's spot is where the feet are, before the seat.
            let socketed: Vec<Spot> = block
                .building
                .part(&instance.part)
                .map(|part| {
                    part.sockets
                        .iter()
                        .filter_map(|socket| {
                            let doing: &[&str] = match (instance.part.as_str(), &socket.id) {
                                ("city:bench" | "city:tram-stop", id)
                                    if id.starts_with("seat-") =>
                                {
                                    &["sit"]
                                }
                                ("city:tram-stop", id) if id.starts_with("wait-") => {
                                    &["wait", "shelter", "read", "rest"]
                                }
                                ("city:newsstand", id) if id.starts_with("browse-") => &["browse"],
                                _ => return None,
                            };
                            let pose = instance.pose.compose(socket.pose);
                            let reach = if socket.id.starts_with("seat-") {
                                SEAT_REACH
                            } else {
                                0.0
                            };
                            let mut spot = spot_at(&pose, [0.0, reach], [0.0, 1.0], doing);
                            spot.node = Some(near([f64::from(spot.at[0]), f64::from(spot.at[1])]));
                            Some(spot)
                        })
                        .collect()
                })
                .unwrap_or_default();
            if !socketed.is_empty() {
                let thing = instance.part.trim_start_matches("city:").replace('-', " ");
                places.push(Place {
                    name: names.the(&thing, &on),
                    node,
                    spots: socketed,
                    tools: Vec::new(),
                });
                continue;
            }
            if let Some((_, thing, spots)) =
                FURNITURE.iter().find(|(part, ..)| *part == instance.part)
            {
                places.push(Place {
                    name: names.the(thing, &on),
                    node,
                    spots: spots
                        .iter()
                        .map(|(at, facing, doing)| {
                            // Each spot is come to by the node nearest it, so
                            // nobody walks through the thing to its far side.
                            let mut spot = spot_at(&instance.pose, *at, *facing, doing);
                            spot.node = Some(near([f64::from(spot.at[0]), f64::from(spot.at[1])]));
                            spot
                        })
                        .collect(),
                    tools: Vec::new(),
                });
            } else if is_stall(&instance.part) {
                // The keeper behind the counter, come to from behind the
                // row; two before it, come to from the lane.
                let back = if at.z < z + BLOCK / 2.0 { -1.0 } else { 1.0 };
                let behind = streets
                    .behind
                    .iter()
                    .find(|(stall, _)| (stall[0] - at.x).hypot(stall[1] - at.z) < 0.1)
                    .map(|(_, node)| *node);
                let noodles = instance.part == "city:noodle-bar";
                let before: &[&str] = if noodles {
                    &["dine", "browse", "chat"]
                } else {
                    &["browse", "chat"]
                };
                let facing = |way: f64| flat([0.0, way]);
                let mut keeper = Spot::new(
                    flat([at.x + KEEPER, at.z + back * 0.95]),
                    facing(-back),
                    &["sell", "stretch"],
                );
                keeper.node = behind;
                let mut spots = vec![keeper];
                spots.extend([-0.6, 0.6].map(|aside| {
                    Spot::new(
                        flat([at.x + aside, at.z - back * 1.15]),
                        facing(back),
                        before,
                    )
                }));
                places.push(Place {
                    name: names.the(if noodles { "noodle bar" } else { "stall" }, &on),
                    node: streets.nearest([at.x, at.z - back * 4.0]),
                    spots,
                    tools: Vec::new(),
                });
            } else if instance.part == "city:lamp" && instance.id.ends_with("-0") {
                // One lamp a side is on the street works' round.
                places.push(Place {
                    name: names.the("lamp", &on),
                    node,
                    // Inside the lamp, away from the kerb, looking up at it.
                    spots: vec![spot_at(
                        &instance.pose,
                        [0.0, 0.9],
                        [0.0, -1.0],
                        &["inspect"],
                    )],
                    tools: Vec::new(),
                });
            }
        }
        // The shops and bars behind the lobbies.
        for tenant in streets.tenants.iter().filter(|t| t.block == block.coords) {
            let (thing, before): (&str, &[&str]) = match tenant.trade {
                Trade::Pantry => ("pantry", &["browse", "chat"]),
                Trade::Noodles => ("noodle shop", &["dine", "browse", "chat"]),
                Trade::Bar => ("bar", &["dine", "chat", "rest"]),
            };
            let standing = |(at, facing, node): &Standing, doing: &[&str]| {
                let mut spot = Spot::new(flat(*at), flat(*facing), doing);
                spot.node = Some(*node);
                spot
            };
            let mut spots = vec![standing(&tenant.keeper, &["sell", "stretch"])];
            spots.extend(tenant.customers.iter().map(|at| standing(at, before)));
            places.push(Place {
                name: names.the(thing, &on),
                node: tenant.customers[0].2,
                spots,
                tools: Vec::new(),
            });
        }
        // The south-west corner, where two crossings meet.
        let corner = [x + CORNER, z + CORNER];
        places.push(Place {
            name: format!("the corner {on}"),
            node: streets.nearest(corner),
            spots: vec![
                Spot::new(
                    flat([corner[0] - 1.1, corner[1] + 1.0]),
                    [-0.7, -0.7],
                    &["guard", "watch", "chat"],
                ),
                Spot::new(
                    flat([corner[0] + 1.0, corner[1] - 1.1]),
                    [-0.7, -0.7],
                    &["guard", "watch", "chat"],
                ),
            ],
            tools: Vec::new(),
        });
        if matches!(block.kind, LotKind::Landmark(_)) {
            let half = BLOCK / 2.0;
            places.push(Place {
                name: format!("the forecourt of {name}"),
                node: streets.nearest([x + half, z + 6.5]),
                spots: [[-4.0, 7.2], [4.0, 7.2], [0.8, 5.0]]
                    .into_iter()
                    .map(|[dx, dz]| {
                        Spot::new(
                            flat([x + half + dx, z + dz]),
                            [0.0, -1.0],
                            &["guard", "watch", "chat", "read", "wait"],
                        )
                    })
                    .collect(),
                tools: Vec::new(),
            });
        }
    }
    places
}

/// Somebody of the city: their name among `people::CITIZENS`, what they are
/// called, the door they live behind, where they work, and their day.
pub struct Citizen {
    /// Their name.
    pub name: &'static str,
    /// What a label calls them.
    pub calling: &'static str,
    /// Their home, by its name.
    pub home: &'static str,
    /// Their work: every place whose name holds one of these, and of those
    /// at most this many.
    pub work: (&'static [&'static str], usize),
    /// Their day.
    pub routine: fn() -> Routine,
}

/// How far from their door somebody's haunts are, metres: the market from
/// either tenement, and the landmark's forecourt.
pub const HAUNT: f64 = 95.0;
/// What a haunt is, by a word of its name: somewhere to eat, talk, look
/// about or wait. Doors, drains and lamps are work and nobody's haunt.
pub const HAUNTS: [&str; 9] = [
    "stall",
    "noodle",
    "pantry",
    " bar ",
    "holo pillar",
    "corner",
    "forecourt",
    "tram stop",
    "bench",
];

/// The four doors people live behind.
const LANTERN_SOUTH: &str = "the south door of Lantern Court";
const LANTERN_NORTH: &str = "the north door of Lantern Court";
const ASH_SOUTH: &str = "the south door of Ash Court";
const ASH_NORTH: &str = "the north door of Ash Court";

/// Who lives where and does what.
pub const CITIZENS: [Citizen; 19] = [
    Citizen {
        name: "clerk",
        calling: "clerk",
        home: LANTERN_SOUTH,
        work: (&["the door of the Pinnacle"], 1),
        routine: routines::clerk,
    },
    Citizen {
        name: "late-clerk",
        calling: "clerk",
        home: ASH_SOUTH,
        work: (&["door on Glass Row"], 1),
        routine: routines::late_clerk,
    },
    Citizen {
        name: "analyst",
        calling: "analyst",
        home: ASH_NORTH,
        work: (&["door on Cable Row"], 1),
        routine: routines::clerk,
    },
    Citizen {
        name: "noodle-vendor",
        calling: "noodle seller",
        home: ASH_SOUTH,
        work: (&["noodle bar at the night market"], 1),
        routine: routines::night_vendor,
    },
    Citizen {
        name: "tea-vendor",
        calling: "shopkeeper",
        home: LANTERN_SOUTH,
        work: (&["the pantry on Cable Row"], 1),
        routine: routines::vendor,
    },
    Citizen {
        name: "news-vendor",
        calling: "barkeeper",
        home: ASH_SOUTH,
        work: (&["the bar on Ash Court"], 1),
        routine: routines::night_vendor,
    },
    Citizen {
        name: "courier",
        calling: "courier",
        home: LANTERN_NORTH,
        work: (&["door on", "door of the Pinnacle"], 6),
        routine: routines::courier,
    },
    Citizen {
        name: "night-courier",
        calling: "courier",
        home: ASH_NORTH,
        work: (&["door of", "door on Glass Row", "door on Signal Row"], 6),
        routine: routines::night_courier,
    },
    Citizen {
        name: "patrol",
        calling: "patrol",
        home: ASH_NORTH,
        work: (
            &[
                "forecourt",
                "the corner at",
                "the corner on Cable Row",
                "the corner on Lantern Court",
            ],
            5,
        ),
        routine: routines::patrol,
    },
    Citizen {
        name: "night-patrol",
        calling: "patrol",
        home: LANTERN_SOUTH,
        work: (
            &[
                "forecourt",
                "the corner at the Pinnacle",
                "the corner on Glass Row",
                "the corner on Signal Row",
                "the corner on Rain Row",
            ],
            5,
        ),
        routine: routines::night_patrol,
    },
    Citizen {
        name: "tenant",
        calling: "resident",
        home: LANTERN_SOUTH,
        work: (&[], 0),
        routine: routines::resident,
    },
    Citizen {
        name: "neighbour",
        calling: "resident",
        home: ASH_SOUTH,
        work: (&[], 0),
        routine: routines::resident,
    },
    Citizen {
        name: "night-owl",
        calling: "resident",
        home: ASH_NORTH,
        work: (&[], 0),
        routine: routines::night_owl,
    },
    Citizen {
        name: "student",
        calling: "student",
        home: LANTERN_NORTH,
        work: (&[], 0),
        routine: routines::night_owl,
    },
    Citizen {
        name: "works",
        calling: "street works",
        home: LANTERN_NORTH,
        work: (
            &[
                "drain on Cable Row",
                "lamp on Cable Row",
                "drain on Kiln Row",
            ],
            8,
        ),
        routine: routines::works,
    },
    Citizen {
        name: "night-works",
        calling: "street works",
        home: ASH_SOUTH,
        work: (
            &[
                "drain at the night market",
                "lamp at the Pinnacle",
                "lamp on Ash Court",
            ],
            8,
        ),
        routine: routines::night_works,
    },
    Citizen {
        name: "bar-keeper",
        calling: "barkeeper",
        home: LANTERN_NORTH,
        work: (&["the bar on Lantern Court"], 1),
        routine: routines::night_vendor,
    },
    Citizen {
        name: "stall-keeper",
        calling: "stallholder",
        home: ASH_NORTH,
        work: (&["the stall at the night market"], 1),
        routine: routines::vendor,
    },
    Citizen {
        name: "noodle-cook",
        calling: "noodle cook",
        home: LANTERN_SOUTH,
        work: (&["the noodle shop on Cable Row"], 1),
        routine: routines::night_vendor,
    },
];

/// The city's village over `blocks`, with each of its people walking and
/// hurrying at the paces `pace_of` gives for their name.
///
/// # Errors
///
/// Somebody whose home or work the district does not have, or who is not
/// among `people::CITIZENS`.
pub fn village(blocks: &[DistrictBlock], pace_of: impl Fn(&str) -> [f32; 2]) -> Result<Village> {
    let streets = streets(blocks);
    let places = places(blocks, &streets);
    let index = |at: usize| u16::try_from(at).context("a few hundred places");
    let mut residents = Vec::new();
    for citizen in &CITIZENS {
        let cast = crate::people::CITIZENS
            .iter()
            .find(|cast| cast.name == citizen.name)
            .with_context(|| format!("nobody is cast as {}", citizen.name))?;
        let home = places
            .iter()
            .position(|place| place.name == citizen.home)
            .with_context(|| format!("the city has no {}", citizen.home))?;
        let (wanted, most) = citizen.work;
        let work: Vec<u16> = places
            .iter()
            .enumerate()
            .filter(|(_, place)| wanted.iter().any(|part| place.name.contains(part)))
            .take(most)
            .map(|(at, _)| index(at))
            .collect::<Result<_>>()?;
        let mut work = work;
        // Their haunts: where they eat, talk and stand about, near home. A
        // routine's tasks are done at these, since a task done "anywhere" is
        // as likely done three blocks off, an evening's walk away.
        let keeps_a_counter = (citizen.routine)()
            .tasks
            .iter()
            .any(|task| task.doing.is("sell"));
        let home_node = streets.nodes[usize::from(places[home].node)];
        for (at, place) in places.iter().enumerate() {
            let [x, z] = streets.nodes[usize::from(place.node)];
            let near = (x - home_node[0]).hypot(z - home_node[1]) <= HAUNT;
            let sold_at = place.offers(&ActivityId::from("sell"));
            let haunt = HAUNTS.iter().any(|kind| place.name.contains(kind));
            if near && haunt && !(keeps_a_counter && sold_at) {
                let at = index(at)?;
                if !work.contains(&at) {
                    work.push(at);
                }
            }
        }
        anyhow::ensure!(
            wanted.is_empty() || !work.is_empty(),
            "{} has nowhere to work: the city has none of {wanted:?}",
            citizen.name
        );
        let [pace, hurry] = pace_of(citizen.name);
        residents.push(Resident {
            name: citizen.name.to_owned(),
            calling: citizen.calling.to_owned(),
            home: index(home)?,
            work,
            pace,
            hurry,
            seed: cast.seed,
            routine: (citizen.routine)(),
            stride: 0.0,
            setting_out: None,
            stopping: None,
        });
    }
    Ok(Village {
        seconds_per_hour: SECONDS_PER_HOUR,
        nodes: streets.nodes.iter().copied().map(flat).collect(),
        node_heights: Vec::new(),
        node_storeys: Vec::new(),
        ways: streets.ways,
        narrows: Vec::new(),
        places,
        residents,
        keep_right: Some(KEEP_RIGHT),
        walls: Vec::new(),
        activities: activities(),
        indoor_activity: Some(ActivityId::from("housework")),
    })
}
