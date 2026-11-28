//! The station as its crew know it: where they sleep, where they work, and the ways
//! between.
//!
//! The content step writes this as `station/people/station.village.ron`, and the game plans
//! the crew's days from it as it plans the hamlet's. Nothing here is a loose number where
//! the built station already knows it. A way's ends are the doorways the plans cut and the
//! spine the walk runs down; a spot is in front of a console, a counter, a rack or the
//! reactor's rail, read from where the section placed it and how deep the kit made it; a
//! sleeper's spot is beside a cabin's bunk.
//!
//! The station's clock is the game's. There is no sunrise to keep: two officers stand the
//! bridge a watch each, a reactor technician keeps the night, and the rest work the day.
//! The watches overlap, so the bridge is never empty and the mess fills at meals.

use std::f64::consts::PI;

use anyhow::{Context, Result, bail, ensure};
use ashlar::furnish::{FurnishRoom, RoomKind};
use ashlar::glam::{DVec2, DVec3};
use ashlar_people_life::{
    ActivityId, Place, Resident, Routine, Spot, Task, Tool, Village,
    Where::{Anywhere, Work},
};
use ashlar_showcase::scifi::station::{bridge, engineering, galley};

use super::Section;
use crate::cast_tables::station_activities;

/// The village's file, under the game's assets.
pub const VILLAGE_FILE: &str = "station/people/station.village.ron";

/// Seconds of play an hour of the station's day takes, as the settlement's.
pub const SECONDS_PER_HOUR: f32 = 60.0;

/// How far in front of what they work at a person stands: from its face to their feet.
pub const STAND_OFF: f64 = 0.36;

/// How far from what they work at a person stands where a tool is laid for the work: the
/// hands come down for it 0.48 m in front of the feet, and the tool lies a little past
/// them.
pub const TOOL_STAND_OFF: f64 = 0.7;

/// How far into a room from its doorway a walker is before they turn off to a spot.
pub const INSIDE: f64 = 0.9;

/// How far to the right of a way the crew keep, metres: a corridor is 2.25 m across, so
/// two people passing keep 0.7 m apart and a body clear of the wall.
pub const KEEP_RIGHT: f32 = 0.35;

/// How near two doorways' middles are for the two rooms that see them to be one doorway:
/// a partition's two faces, or a bulkhead's collar of 0.6 m between two sections.
const SAME_DOOR: f64 = 0.7;

/// The rooms nobody of the crew goes into: the collar and the airlock, whose doors are
/// cycled from a panel, and the head.
const OFF_LIMITS: [&str; 3] = ["collar", "airlock", "head"];

/// A fitting somebody works at: the id of the kit instance or thing, what is done in
/// front of it, how deep it stands from its back, and, for a fitting the kit does not
/// stand against a wall, how far its face is from where it was placed.
struct Fitting {
    id: &'static str,
    doing: &'static [&'static str],
    depth: f64,
    stand: f64,
}

const fn fitting(id: &'static str, doing: &'static [&'static str], depth: f64) -> Fitting {
    Fitting {
        id,
        doing,
        depth,
        stand: STAND_OFF,
    }
}

/// A fitting whose spot has a tool laid before it: stood at further off, so the hands come
/// down for the tool on open deck and not under the fitting.
const fn with_tool(id: &'static str, doing: &'static [&'static str], depth: f64) -> Fitting {
    Fitting {
        id,
        doing,
        depth,
        stand: TOOL_STAND_OFF,
    }
}

/// The depth of a console, from the kit's footprint of `scifi:console`.
const CONSOLE: f64 = 0.62;
/// And of a cargo rack.
const RACK: f64 = 0.6;
/// And of a generator.
const GENERATOR: f64 = 1.12;
/// The depth of a seed bench in hydroponics, as the kit builds it.
const SEED_BENCH: f64 = 0.6;
/// How far the dock's pallet bay reaches north of its middle, which is where it is placed.
const PALLET_HALF: f64 = 0.95;

/// Where the crew work, by place: what each fitting is, and what is done at it.
fn fittings(place: &str) -> Vec<Fitting> {
    match place {
        "the bridge" => vec![
            // The two consoles either side of the helm face its seats, and are worked from
            // them; these three are worked standing.
            fitting("console-bridge-1", &["operate"], CONSOLE),
            fitting("console-bridge-4", &["operate"], CONSOLE),
            fitting("console-bridge-5", &["operate"], CONSOLE),
        ],
        "the galley" => vec![
            fitting("counter-galley-1", &["cook"], galley::COUNTER[1]),
            fitting("oven-galley-1", &["cook"], galley::OVEN[2]),
            fitting("counter-galley-2", &["cook"], galley::COUNTER[1]),
        ],
        // Looked over shelf by shelf, up to the top one, with nothing in hand: a tool laid
        // here would be the hab's twenty-sixth loose file, one more than its share.
        "the stores" => vec![
            fitting("stores/rack-1", &["inspect"], RACK),
            fitting("stores/rack-2", &["inspect"], RACK),
            fitting("stores/rack-3", &["inspect"], RACK),
        ],
        "engineering" => vec![
            fitting("console-engineering-1", &["adjust"], CONSOLE),
            with_tool("engineering/generator-1", &["mend"], GENERATOR),
            fitting("engineering/generator-2", &["mend", "adjust"], GENERATOR),
            fitting("manifold-1", &["adjust"], 0.45),
            fitting(
                "bench-engineering",
                &["adjust", "mend"],
                engineering::BENCH[0],
            ),
        ],
        // The racks behind the pallet bay are reached over it, and crates stand before the
        // one at the airlock's end; only the east rack is stood at. The bay is looked over
        // from its north side.
        "the dock" => vec![
            with_tool("pallet-dock-1", &["inspect"], PALLET_HALF),
            with_tool("dock/rack-1", &["read"], RACK),
            fitting("console-dock-1", &["operate"], CONSOLE),
        ],
        "the corridor" => vec![fitting("corridor/panel", &["adjust"], 0.19)],
        // The seed benches along the north wall, where the samples are potted on; the racks'
        // aisles are too narrow to lay a tray down in.
        "hydroponics" => vec![
            with_tool("bench-hydro-2", &["tend"], SEED_BENCH),
            fitting("bench-hydro-3", &["tend"], SEED_BENCH),
        ],
        _ => Vec::new(),
    }
}

/// A doorway between two rooms the crew go into: its middle, and each room's key and the
/// way into it.
#[derive(Clone, Debug)]
struct Doorway {
    at: DVec2,
    rooms: Vec<(String, DVec2)>,
}

/// The ways as they are laid: nodes, ways and narrows.
#[derive(Default)]
struct Graph {
    nodes: Vec<[f32; 2]>,
    links: Vec<[u16; 2]>,
    narrows: Vec<u16>,
}

impl Graph {
    /// The node at `at`, or a new one there.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the station is a few tens of metres across"
    )]
    fn node(&mut self, at: DVec2) -> u16 {
        let flat = [at.x as f32, at.y as f32];
        if let Some(known) = self
            .nodes
            .iter()
            .position(|n| (n[0] - flat[0]).hypot(n[1] - flat[1]) < 0.05)
        {
            return u16::try_from(known).expect("a few dozen nodes");
        }
        self.nodes.push(flat);
        u16::try_from(self.nodes.len() - 1).expect("a few dozen nodes")
    }

    fn way(&mut self, a: u16, b: u16) {
        if a != b && !self.links.iter().any(|w| *w == [a, b] || *w == [b, a]) {
            self.links.push([a, b]);
        }
    }

    fn at(&self, node: u16) -> DVec2 {
        let [x, z] = self.nodes[usize::from(node)];
        DVec2::new(f64::from(x), f64::from(z))
    }

    /// The node nearest `at` among `of`.
    fn nearest(&self, at: DVec2, of: &[u16]) -> u16 {
        *of.iter()
            .min_by(|a, b| {
                self.at(**a)
                    .distance(at)
                    .total_cmp(&self.at(**b).distance(at))
            })
            .expect("a room has a node")
    }
}

/// Every room the crew go into, keyed `<section>/<room>`.
fn rooms(sections: &[Section]) -> Vec<(String, &FurnishRoom)> {
    sections
        .iter()
        .flat_map(|section| {
            section
                .rooms
                .iter()
                .filter(|room| !OFF_LIMITS.contains(&room.id.as_str()))
                .map(move |room| (format!("{}/{}", section.id, room.id), room))
        })
        .collect()
}

/// The doorways between rooms the crew go into, each seen from both its rooms.
fn doorways(rooms: &[(String, &FurnishRoom)]) -> Vec<Doorway> {
    let mut out: Vec<Doorway> = Vec::new();
    for (key, room) in rooms {
        for opening in room.openings.iter().filter(|opening| opening.door) {
            let at = DVec2::from_array(opening.at);
            let inward = DVec2::from_array(opening.inward);
            if let Some(known) = out.iter_mut().find(|d| d.at.distance(at) < SAME_DOOR) {
                known.at = known.at.midpoint(at);
                known.rooms.push((key.clone(), inward));
            } else {
                out.push(Doorway {
                    at,
                    rooms: vec![(key.clone(), inward)],
                });
            }
        }
    }
    // A doorway into a room nobody goes into is no way at all.
    out.retain(|door| door.rooms.len() == 2);
    out
}

/// Where a placed thing or kit instance of `sections` called `id` stands: its point and
/// which way its face looks, `+Z` turned by its yaw.
fn placed(sections: &[Section], id: &str) -> Result<(DVec2, DVec2)> {
    for section in sections {
        let pose = section
            .placements
            .iter()
            .find(|placement| placement.id.as_str() == id)
            .map(|placement| placement.pose)
            .or_else(|| {
                section
                    .building
                    .recipe()
                    .instances
                    .iter()
                    .find(|instance| instance.id == id)
                    .map(|instance| instance.pose)
            });
        if let Some(pose) = pose {
            let at = pose.translation;
            let face = pose.rotation * DVec3::Z;
            return Ok((
                DVec2::new(at[0], at[2]),
                DVec2::new(face.x, face.z).normalize(),
            ));
        }
    }
    bail!("the station places nothing called {id}")
}

/// A spot in front of a fitting: `depth` out from where it stands and `STAND_OFF` more,
/// facing it.
fn before(at: DVec2, face: DVec2, depth: f64, stand: f64, doing: &[&str]) -> Spot {
    let feet = at + face * (depth + stand);
    Spot::new(flat(feet), flat(-face), doing)
        .at_height(0.0)
        .on_storey(0)
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the station is a few tens of metres across"
)]
fn flat(v: DVec2) -> [f32; 2] {
    [v.x as f32, v.y as f32]
}

fn room<'a>(rooms: &'a [(String, &'a FurnishRoom)], key: &str) -> Result<&'a FurnishRoom> {
    rooms
        .iter()
        .find(|(known, _)| known == key)
        .map(|(_, room)| *room)
        .with_context(|| format!("the station has no room {key}"))
}

/// The station's ways and places, from its sections as the content step builds them.
///
/// # Errors
///
/// A room, doorway or fitting the station does not have.
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the station, section by section"
)]
pub fn places(
    sections: &[Section],
) -> Result<(Vec<[f32; 2]>, Vec<[u16; 2]>, Vec<u16>, Vec<Place>)> {
    let rooms = rooms(sections);
    let doors = doorways(&rooms);
    let mut ways = Graph::default();
    // The nodes of each room: a doorway's node is its middle, a narrow; inside a room one
    // is a step in from it, and in a corridor on the spine, where the walk runs.
    let spine = super::WALK[0][1];
    let mut inside: Vec<(String, Vec<u16>)> =
        rooms.iter().map(|(k, _)| (k.clone(), vec![])).collect();
    for door in &doors {
        let middle = ways.node(door.at);
        ways.narrows.push(middle);
        for (key, inward) in &door.rooms {
            let kind = room(&rooms, key)?.kind;
            let on_spine = (door.at.y - spine).abs() < 1e-3;
            let step = if kind == RoomKind::Hall && !on_spine {
                DVec2::new(door.at.x, spine)
            } else {
                door.at + *inward * INSIDE
            };
            let node = ways.node(step);
            ways.way(middle, node);
            if let Some((_, nodes)) = inside.iter_mut().find(|(k, _)| k == key) {
                nodes.push(node);
            }
        }
    }
    // Where a corridor is narrowed by something standing in it, a case or a crate against
    // its wall, the walk goes straight down its middle: nobody keeps right past it.
    for section in sections {
        for room in section
            .rooms
            .iter()
            .filter(|room| room.kind == RoomKind::Hall)
        {
            let key = format!("{}/{}", section.id, room.id);
            let mut beside = Vec::new();
            for placement in section.placements.iter().filter(|p| {
                p.host.is_none()
                    && p.room.as_deref() == Some(room.id.as_str())
                    && ["scifi:cargo-case", "scifi:crate"].contains(&p.family.as_str())
            }) {
                let at = placement.pose.translation;
                let node = ways.node(DVec2::new(at[0], spine));
                ways.narrows.push(node);
                beside.push(node);
            }
            if let Some((_, nodes)) = inside.iter_mut().find(|(k, _)| *k == key) {
                nodes.extend(beside);
            }
        }
    }
    // Along a corridor, the dock and the bridge's spine, its nodes in a line.
    for (_, nodes) in &mut inside {
        let mut line: Vec<u16> = nodes
            .iter()
            .copied()
            .filter(|n| (ways.at(*n).y - spine).abs() < 1e-3)
            .collect();
        line.sort_by(|a, b| ways.at(*a).x.total_cmp(&ways.at(*b).x));
        line.dedup();
        for pair in line.windows(2) {
            ways.way(pair[0], pair[1]);
        }
        nodes.sort_unstable();
        nodes.dedup();
    }
    let nodes_of = |key: &str| -> Vec<u16> {
        inside
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, n)| n.clone())
            .unwrap_or_default()
    };

    let mut places = Vec::new();
    // A place of fittings: a spot before each, come to by the room's node nearest it.
    let fitted = |ways: &mut Graph, name: &str, key: &str, extra: &[u16]| -> Result<Place> {
        let mut nodes = nodes_of(key);
        nodes.extend_from_slice(extra);
        let mut spots = Vec::new();
        for f in fittings(name) {
            let (at, face) = placed(sections, f.id)?;
            let spot = before(at, face, f.depth, f.stand, f.doing);
            let by = ways.nearest(DVec2::from(spot.at.map(f64::from)), &nodes);
            spots.push(spot.by(by));
        }
        ensure!(!spots.is_empty(), "{name} has nowhere to work");
        Ok(Place {
            name: name.to_owned(),
            node: nodes[0],
            spots,
            tools: Vec::new(),
        })
    };

    // The cabins: a sleeper is beside the bunk, behind its curtain. Two cabins for eight,
    // shared by watches.
    for (number, key) in [(1, "station-hab/cabin-1"), (2, "station-hab/cabin-2")] {
        let (bunk, face) = placed(sections, &format!("cabin-{number}/bunk"))?;
        let node = nodes_of(key)[0];
        // The bunk is 0.9 m deep from the wall: one turning in stands beside it, at its end
        // nearer the door, and is behind its curtain, out of sight, until they come out.
        let door = DVec2::new(0.0, (ways.at(node).y - bunk.y).signum());
        let stand = bunk + face * (0.9 + 0.5) + door * 0.5;
        places.push(Place {
            name: format!("cabin {}", ["one", "two"][number - 1]),
            node,
            spots: vec![
                Spot::new(flat(stand), flat(-face), &["sleep", "housework", "rest"])
                    .at_height(0.0)
                    .on_storey(0),
            ],
            tools: Vec::new(),
        });
    }

    // The bridge: round the chart table, which stands on the spine before the helm, to
    // the consoles about the helm and the one on the south wall.
    let bridge_key = "station-bridge/bridge";
    let (chart, _) = placed(sections, "chart-bridge")?;
    // Round the table by its corners, far enough out that a body clears it, and straight
    // over each: nobody keeps right of a way this short.
    let clear = 0.6;
    let [across, deep] = [
        bridge::CHART[0] * 0.5 + clear,
        bridge::CHART[2] * 0.5 + clear,
    ];
    let west = ways.node(chart - DVec2::new(across, 0.0));
    let entry = nodes_of(bridge_key)[0];
    ways.way(entry, west);
    let mut round = vec![west];
    for side in [-1.0, 1.0] {
        let back = ways.node(chart + DVec2::new(-across, side * deep));
        let fore = ways.node(chart + DVec2::new(across, side * deep));
        ways.way(west, back);
        ways.way(back, fore);
        round.extend([back, fore]);
    }
    ways.narrows.extend(round.iter().copied());
    let mut the_bridge = fitted(&mut ways, "the bridge", bridge_key, &round)?;
    // The console on the south wall is come to from a stride in front of it, so a walk to it
    // from a console by the helm does not cut across that one's corner.
    if let Some(spot) = the_bridge.spots.get_mut(2) {
        let before = DVec2::new(f64::from(spot.at[0]), f64::from(spot.at[1]))
            + DVec2::new(f64::from(spot.facing[0]), f64::from(spot.facing[1])) * -0.8;
        let near = ways.nearest(before, &round);
        let own = ways.node(before);
        ways.way(near, own);
        ways.narrows.push(own);
        spot.node = Some(own);
    }
    // The officer of the watch stands at the chart table, at its west end; and somebody
    // off watch looks out of the north viewport.
    the_bridge.spots.push(
        Spot::new(
            flat(chart - DVec2::new(bridge::CHART[0] * 0.5 + STAND_OFF - 0.05, 0.0)),
            [1.0, 0.0],
            &["guard"],
        )
        .by(west)
        .at_height(0.0)
        .on_storey(0),
    );
    // The north viewport is in the north wall; one looks out of it from a stride in.
    let (north, _) = placed(sections, "viewport-bridge-view-north")?;
    let look = north - DVec2::new(0.0, 0.75);
    let near = ways.nearest(look, &round);
    the_bridge.spots.push(
        Spot::new(flat(look), [0.0, 1.0], &["watch"])
            .by(near)
            .at_height(0.0)
            .on_storey(0),
    );
    places.push(the_bridge);

    // The mess: the crew stand at the north ends of its two tables at a meal, and talk by
    // the counter.
    let mess_key = "station-hab/mess";
    let mess_node = nodes_of(mess_key)[0];
    let mut mess = Vec::new();
    for table in ["table-mess-1", "table-mess-2"] {
        let (at, _) = placed(sections, table)?;
        // The table's length runs north and south from where it stands.
        // Three stand round each table's north end; the benches run down its sides, and the
        // planter stands at its south end.
        let end = at + DVec2::new(0.0, 0.8 + 0.35);
        for side in [-1.0, 0.0, 1.0] {
            let feet = end + DVec2::new(side * 0.5, 0.25 * (1.0 - side * side));
            mess.push(
                Spot::new(flat(feet), flat(DVec2::new(-side * 0.3, -1.0)), &["dine"])
                    .at_height(0.0)
                    .on_storey(0),
            );
        }
    }
    let (screen, face) = placed(sections, "screen-mess-1")?;
    let talk = screen + face * 1.6;
    for (dx, dz) in [(0.0, 0.0), (0.7, 0.55), (0.7, -0.55)] {
        mess.push(
            Spot::new(
                flat(talk + DVec2::new(dx, dz)),
                flat(DVec2::new(-dx, -dz).normalize_or(-face)),
                &["chat", "rest"],
            )
            .at_height(0.0)
            .on_storey(0),
        );
    }
    places.push(Place {
        name: "the mess".to_owned(),
        node: mess_node,
        spots: mess,
        tools: Vec::new(),
    });

    places.push(fitted(&mut ways, "the galley", "station-hab/galley", &[])?);
    places.push(fitted(&mut ways, "the stores", "station-hab/stores", &[])?);
    places.push(fitted(
        &mut ways,
        "the corridor",
        "station-hab/corridor",
        &[],
    )?);

    // Hydroponics: aisles between the rack rows, off the middle aisle from the door, with a
    // spot at each bay of a rack on either side.
    let hydro_key = "station-works/hydro";
    let hydro_entry = nodes_of(hydro_key)[0];
    // The middle aisle runs north from the door to the seed benches.
    let (bench, bench_face) = placed(sections, "bench-hydro-2")?;
    let north = ways.node(DVec2::new(
        ways.at(hydro_entry).x,
        bench.y + bench_face.y * (SEED_BENCH + TOOL_STAND_OFF),
    ));
    ways.way(hydro_entry, north);
    ways.narrows.push(north);
    let mut hydro = fitted(&mut ways, "hydroponics", hydro_key, &[north])?.spots;
    let depth = ashlar_showcase::scifi::station::hydro::RACK_DEPTH;
    for (south, north) in [("rack-sw", "rack-mw"), ("rack-se", "rack-me")] {
        // Each rack stands with its back to where it is placed and its face `depth` out.
        let (s_at, s_face) = placed(sections, south)?;
        let (n_at, n_face) = placed(sections, north)?;
        let south_row = s_at.y + s_face.y * depth;
        let north_row = n_at.y + n_face.y * depth;
        let aisle = f64::midpoint(south_row, north_row);
        ensure!(
            (north_row - south_row).abs() * 0.5 >= STAND_OFF - 0.05,
            "the aisle between {south} and {north} is too narrow to stand in"
        );
        let middle = ways.node(DVec2::new(ways.at(hydro_entry).x, aisle));
        ways.way(hydro_entry, middle);
        let end = ways.node(DVec2::new(s_at.x, aisle));
        ways.way(middle, end);
        // The aisle is a metre across: it is walked down its middle.
        ways.narrows.extend([middle, end]);
        // One works the south rack west of the aisle's end, the other the north rack east
        // of it, facing each.
        for (bay, face) in [(-0.6, s_face), (0.65, n_face)] {
            let feet = DVec2::new(s_at.x + bay, aisle);
            hydro.push(
                Spot::new(
                    flat(feet),
                    flat(DVec2::new(0.0, -face.y.signum())),
                    &["tend"],
                )
                .by(end)
                .at_height(0.0)
                .on_storey(0),
            );
        }
    }
    places.push(Place {
        name: "hydroponics".to_owned(),
        node: hydro_entry,
        spots: hydro,
        tools: Vec::new(),
    });

    // Engineering: a walk round the reactor's rail, and the machines along the walls.
    let eng_key = "station-works/engineering";
    let (reactor, _) = placed(sections, "reactor")?;
    let walk_round = engineering::RING + 0.95;
    let mut ring = Vec::new();
    for k in 0..8 {
        let a = f64::from(k) * PI / 4.0;
        ring.push(ways.node(reactor + DVec2::new(a.cos(), a.sin()) * walk_round));
    }
    for k in 0..ring.len() {
        ways.way(ring[k], ring[(k + 1) % ring.len()]);
    }
    let eng_entry = nodes_of(eng_key)[0];
    let to_ring = ways.nearest(ways.at(eng_entry), &ring);
    ways.way(eng_entry, to_ring);
    places.push(fitted(&mut ways, "engineering", eng_key, &ring)?);
    let mut gallery = Vec::new();
    for k in [1_u8, 3, 5, 7] {
        let a = f64::from(k) * PI / 4.0;
        let out = DVec2::new(a.cos(), a.sin());
        // The scanner is laid at the first, which is stood at further from the rail.
        let stand = if k == 1 { TOOL_STAND_OFF } else { 0.45 };
        let feet = reactor + out * (engineering::RING + stand);
        gallery.push(
            Spot::new(flat(feet), flat(-out), &["inspect"])
                .by(ring[usize::from(k)])
                .at_height(0.0)
                .on_storey(0),
        );
    }
    places.push(Place {
        name: "the reactor".to_owned(),
        node: ring[0],
        spots: gallery,
        tools: Vec::new(),
    });

    // The dock is crossed on the spine; its middle is a node of its own, by the pallet bay.
    let dock_key = "station-dock/dock";
    let ends = nodes_of(dock_key);
    let (pallet, _) = placed(sections, "pallet-dock-1")?;
    let middle = ways.node(DVec2::new(pallet.x, spine));
    for end in &ends {
        if (ways.at(*end).y - spine).abs() < 1e-3 {
            ways.way(*end, middle);
        }
    }
    let mut dock = fitted(&mut ways, "the dock", dock_key, &[middle])?;
    // The viewport is in the north wall; one looks out of it from a stride in.
    let (view, _) = placed(sections, "viewport-dock-view")?;
    let look = view - DVec2::new(0.0, 0.8);
    dock.spots.push(
        Spot::new(flat(look), [0.0, 1.0], &["watch"])
            .by(middle)
            .at_height(0.0)
            .on_storey(0),
    );
    places.push(dock);

    Ok((ways.nodes, ways.links, ways.narrows, places))
}

/// One of the crew, as the village has them: their name among the cast, their calling,
/// their cabin, their places of work, and their routine.
struct Berth {
    name: &'static str,
    calling: &'static str,
    cabin: &'static str,
    work: &'static [&'static str],
    routine: fn() -> Routine,
}

/// Who sleeps where and works where. Two cabins for eight: each is shared by people who
/// do not sleep at the same hours.
const BERTHS: [Berth; 8] = [
    Berth {
        name: "officer",
        calling: "officer of the day watch",
        cabin: "cabin two",
        work: &["the bridge"],
        routine: day_watch,
    },
    Berth {
        name: "night-officer",
        calling: "officer of the night watch",
        cabin: "cabin one",
        work: &["the bridge"],
        routine: night_watch,
    },
    Berth {
        name: "engineer",
        calling: "engineer",
        cabin: "cabin one",
        work: &["engineering", "the reactor", "the corridor", "the bridge"],
        routine: engineer,
    },
    Berth {
        name: "reactor-tech",
        calling: "reactor technician",
        cabin: "cabin two",
        work: &["the reactor", "engineering", "the bridge"],
        routine: reactor_night,
    },
    Berth {
        name: "botanist",
        calling: "botanist",
        cabin: "cabin two",
        work: &["hydroponics", "the stores"],
        routine: botanist,
    },
    Berth {
        name: "medic",
        calling: "medic",
        cabin: "cabin one",
        work: &["hydroponics", "the stores", "the dock"],
        routine: medic,
    },
    Berth {
        name: "cook",
        calling: "cook",
        cabin: "cabin two",
        work: &["the galley", "the stores", "the dock"],
        routine: cook,
    },
    Berth {
        name: "dock-hand",
        calling: "dock hand",
        cabin: "cabin one",
        work: &["the dock", "the stores"],
        routine: dock_hand,
    },
];

/// Breakfast, lunch and dinner at the mess: the hours the day crew eat at.
const BREAKFAST: [f32; 2] = [6.0, 6.5];
const LUNCH: [f32; 2] = [12.25, 12.75];
/// The officer of the day lunches first, while the engineer has the bridge.
const OFFICERS_LUNCH: [f32; 2] = [12.0, 12.25];
const DINNER: [f32; 2] = [18.75, 19.25];
/// A meal's length, minutes of the clock.
const MEAL: [f32; 2] = [35.0, 50.0];

fn meal(hours: [f32; 2]) -> Task {
    Task::new("dine", Anywhere, hours, MEAL).must()
}

/// The officer of the day watch: on the bridge from six to the evening, at the chart table
/// and the consoles, relieved at the morning and the evening handovers.
fn day_watch() -> Routine {
    Routine {
        wake: 5.25,
        bed: 22.0,
        tasks: vec![
            Task::new("dine", Anywhere, [5.5, 5.75], [25.0, 30.0]).must(),
            Task::new("guard", Work, [5.75, 18.5], [90.0, 180.0]).weight(10.0),
            Task::new("operate", Work, [5.75, 18.5], [40.0, 80.0]).weight(5.0),
            meal(OFFICERS_LUNCH),
            meal(DINNER),
            Task::new("chat", Anywhere, [19.5, 21.5], [40.0, 90.0]).weight(4.0),
            Task::new("watch", Anywhere, [19.5, 21.5], [20.0, 40.0]).weight(2.0),
        ],
    }
}

/// The officer of the night watch, who sleeps by day: up for the evening meal, on the
/// bridge from before the day watch goes off to after it comes on.
fn night_watch() -> Routine {
    Routine {
        wake: 16.5,
        bed: 7.75,
        tasks: vec![
            Task::new("dine", Anywhere, [17.0, 17.25], [25.0, 30.0]).must(),
            Task::new("guard", Work, [17.75, 6.75], [90.0, 180.0]).weight(10.0),
            Task::new("operate", Work, [17.75, 6.75], [40.0, 80.0]).weight(5.0),
            Task::new("dine", Anywhere, [0.25, 0.5], MEAL).must(),
            Task::new("dine", Anywhere, [6.75, 7.0], [25.0, 35.0]).must(),
        ],
    }
}

/// The engineer: the machines all day, and the bridge while the officer of the day is at
/// lunch.
fn engineer() -> Routine {
    Routine {
        wake: 5.5,
        bed: 22.0,
        tasks: vec![
            meal(BREAKFAST),
            Task::new("mend", Work, [6.5, 17.5], [60.0, 120.0]).weight(5.0),
            Task::new("adjust", Work, [6.5, 17.5], [40.0, 90.0]).weight(4.0),
            Task::new("inspect", Work, [6.5, 17.5], [30.0, 60.0]).weight(3.0),
            Task::new("operate", Work, [11.5, 11.75], [130.0, 150.0]).must(),
            Task::new("dine", Anywhere, [14.0, 14.5], MEAL).must(),
            meal(DINNER),
            Task::new("chat", Anywhere, [19.5, 21.5], [40.0, 90.0]).weight(4.0),
        ],
    }
}

/// The reactor technician keeps the night: the reactor and the machines, and the bridge
/// while the officer of the night is at the midnight meal.
fn reactor_night() -> Routine {
    Routine {
        wake: 16.75,
        bed: 8.75,
        tasks: vec![
            Task::new("dine", Anywhere, [17.0, 17.25], [25.0, 30.0]).must(),
            Task::new("inspect", Work, [17.75, 7.5], [40.0, 90.0]).weight(5.0),
            Task::new("adjust", Work, [17.75, 7.5], [40.0, 80.0]).weight(4.0),
            Task::new("mend", Work, [17.75, 7.5], [40.0, 80.0]).weight(2.0),
            Task::new("operate", Work, [0.0, 0.25], [80.0, 95.0]).must(),
            Task::new("dine", Anywhere, [1.75, 2.0], MEAL).must(),
            Task::new("dine", Anywhere, [7.5, 7.75], [25.0, 35.0]).must(),
        ],
    }
}

/// The botanist: the racks all day, the stores now and then.
fn botanist() -> Routine {
    Routine {
        wake: 6.0,
        bed: 22.25,
        tasks: vec![
            meal(BREAKFAST),
            Task::new("tend", Work, [7.0, 17.75], [60.0, 150.0]).weight(8.0),
            Task::new("inspect", Work, [8.0, 17.0], [20.0, 40.0]).weight(1.0),
            meal(LUNCH),
            meal(DINNER),
            Task::new("chat", Anywhere, [19.5, 21.75], [40.0, 90.0]).weight(4.0),
            Task::new("watch", Anywhere, [19.5, 21.75], [20.0, 40.0]).weight(2.0),
        ],
    }
}

/// The medic has no medbay here: the racks' samples and the stores' kit, and an eye on
/// everybody at meals.
fn medic() -> Routine {
    Routine {
        wake: 6.25,
        bed: 22.5,
        tasks: vec![
            meal(BREAKFAST),
            Task::new("inspect", Work, [7.5, 17.5], [40.0, 80.0]).weight(4.0),
            Task::new("read", Work, [7.5, 17.5], [30.0, 60.0]).weight(3.0),
            Task::new("tend", Work, [9.0, 16.0], [40.0, 80.0]).weight(1.5),
            meal(LUNCH),
            meal(DINNER),
            Task::new("chat", Anywhere, [19.5, 22.0], [40.0, 90.0]).weight(4.0),
            Task::new("watch", Anywhere, [19.5, 22.0], [20.0, 40.0]).weight(2.0),
        ],
    }
}

/// The cook is up first, at the galley before every meal, and eats after it.
fn cook() -> Routine {
    Routine {
        wake: 4.5,
        bed: 21.5,
        tasks: vec![
            Task::new("cook", Work, [4.75, 5.0], [55.0, 65.0]).must(),
            Task::new("dine", Anywhere, [6.5, 6.75], MEAL).must(),
            Task::new("read", Work, [7.5, 10.0], [30.0, 60.0]).weight(3.0),
            Task::new("inspect", Work, [7.5, 10.0], [30.0, 60.0]).weight(2.0),
            Task::new("cook", Work, [10.75, 11.0], [70.0, 85.0]).must(),
            Task::new("dine", Anywhere, [13.0, 13.25], MEAL).must(),
            Task::new("cook", Work, [16.75, 17.0], [80.0, 95.0]).must(),
            Task::new("dine", Anywhere, [19.25, 19.5], MEAL).must(),
            Task::new("chat", Anywhere, [19.75, 21.25], [30.0, 60.0]).weight(3.0),
        ],
    }
}

/// The dock hand: what comes in and goes out, and the stores it goes to.
fn dock_hand() -> Routine {
    Routine {
        wake: 5.75,
        bed: 22.0,
        tasks: vec![
            meal(BREAKFAST),
            Task::new("inspect", Work, [7.0, 17.5], [40.0, 90.0]).weight(4.0),
            Task::new("read", Work, [7.0, 17.5], [30.0, 60.0]).weight(3.0),
            Task::new("operate", Work, [7.0, 17.5], [30.0, 60.0]).weight(2.0),
            meal(LUNCH),
            meal(DINNER),
            Task::new("chat", Anywhere, [19.5, 21.5], [40.0, 90.0]).weight(4.0),
            Task::new("watch", Anywhere, [19.5, 21.5], [20.0, 40.0]).weight(2.0),
        ],
    }
}

/// The station's village, with each of the crew walking and hurrying at the paces
/// `pace_of` gives for their name, and their seeds from `seed_of`.
///
/// # Errors
///
/// As [`places`], or a berth naming a place the station does not have.
pub fn village(
    sections: &[Section],
    pace_of: impl Fn(&str) -> [f32; 2],
    seed_of: impl Fn(&str) -> u64,
) -> Result<Village> {
    let (nodes, ways, narrows, mut places) = places(sections)?;
    tool_spots(&mut places)?;
    let place = |name: &str| -> Result<u16> {
        let at = places
            .iter()
            .position(|place| place.name == name)
            .with_context(|| format!("the station has no place {name}"))?;
        Ok(u16::try_from(at)?)
    };
    let mut residents = Vec::new();
    for berth in &BERTHS {
        residents.push(Resident {
            name: berth.name.to_owned(),
            calling: berth.calling.to_owned(),
            home: place(berth.cabin)?,
            work: berth
                .work
                .iter()
                .map(|name| place(name))
                .collect::<Result<_>>()?,
            pace: pace_of(berth.name)[0],
            hurry: pace_of(berth.name)[1],
            seed: seed_of(berth.name),
            routine: (berth.routine)(),
            stride: 0.0,
            setting_out: None,
            stopping: None,
        });
    }
    let node_count = nodes.len();
    Ok(Village {
        seconds_per_hour: SECONDS_PER_HOUR,
        nodes,
        node_heights: vec![0.0; node_count],
        node_storeys: vec![Some(0); node_count],
        ways,
        narrows,
        places,
        residents,
        keep_right: Some(KEEP_RIGHT),
        activities: station_activities(),
        indoor_activity: Some(ActivityId::from("housework")),
    })
}

/// The names of the crew the village has, in its order.
#[must_use]
pub fn crew_names() -> Vec<&'static str> {
    BERTHS.iter().map(|berth| berth.name).collect()
}

/// A tool of the crew's work lying at a place, for the content step to lay and the village
/// to name: the place, the work, which spot of it, the thing's id and the kit's choice.
pub struct Laid {
    /// The place's name.
    pub place: &'static str,
    /// The work it is for.
    pub doing: &'static str,
    /// What the kit's `scifi:hand-tool` is asked for.
    pub tool: &'static str,
    /// The id the station places it by, which the game finds it by.
    pub id: &'static str,
}

/// The tools of the crew's work.
pub const TOOLS: [Laid; 5] = [
    Laid {
        place: "engineering",
        doing: "mend",
        tool: "torque-driver",
        id: "tool-engineering-driver",
    },
    Laid {
        place: "the reactor",
        doing: "inspect",
        tool: "scanner",
        id: "tool-reactor-scanner",
    },
    Laid {
        place: "hydroponics",
        doing: "tend",
        tool: "sample-tray",
        id: "tool-hydro-tray",
    },
    Laid {
        place: "the dock",
        doing: "inspect",
        tool: "scanner",
        id: "tool-dock-scanner",
    },
    Laid {
        place: "the dock",
        doing: "read",
        tool: "datapad",
        id: "tool-dock-pad",
    },
];

/// Where on each of the kit's hand tools the near hand holds it, in its own frame, and
/// whether it takes both hands: as the kit's `scifi:hand-tool` says of each.
#[must_use]
pub fn grip_of(tool: &str) -> ([f32; 3], bool) {
    match tool {
        "datapad" => ([0.1225, 0.0095, 0.097], true),
        "scanner" => ([0.067, 0.025, 0.041], false),
        "torque-driver" => ([0.102, 0.02, 0.028], false),
        _ => ([0.215, 0.054, 0.13], true),
    }
}

/// The take each tool's work is done in, which says which hand works furthest from the
/// chest.
#[must_use]
pub fn work_take(doing: &str) -> &'static str {
    match doing {
        "mend" => "crouch-panel",
        "inspect" => "inspect-up",
        "tend" => "tend-rack",
        _ => "read-pad",
    }
}

/// The spot of `place` each tool lies at: the first that takes its work.
///
/// # Errors
///
/// A place with no spot for the tool's work.
pub fn tool_spots(places: &mut [Place]) -> Result<Vec<(usize, u16)>> {
    let mut out = Vec::new();
    for laid in &TOOLS {
        let index = places
            .iter()
            .position(|p| p.name == laid.place)
            .with_context(|| format!("no place {}", laid.place))?;
        let spot = places[index]
            .spots
            .iter()
            .position(|s| s.doing.iter().any(|a| a.is(laid.doing)))
            .with_context(|| format!("{} has nowhere to {:?}", laid.place, laid.doing))?;
        let spot = u16::try_from(spot)?;
        let (grip, both_hands) = grip_of(laid.tool);
        places[index].tools.push(Tool {
            doing: ActivityId::from(laid.doing),
            thing: laid.id.to_owned(),
            spot: Some(spot),
            grip,
            both_hands,
            socket: None,
        });
        out.push((index, spot));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use ashlar_people_life::Life;

    use super::*;

    fn life() -> (Life, Vec<[f64; 2]>) {
        let sections = crate::station::sections().expect("the station builds");
        let bridge = sections
            .iter()
            .flat_map(|s| &s.rooms)
            .find(|r| r.id == "bridge")
            .expect("a bridge")
            .ring
            .clone();
        let village = village(
            &sections,
            |_| [1.3, 2.6],
            |name| u64::try_from(name.len()).expect("a short name"),
        )
        .expect("the station's village");
        (
            Life::new(village).expect("the station's village holds together"),
            bridge,
        )
    }

    /// Whether `resident` is in the bridge's room at `hour` of `day`, at work or walking.
    fn on_bridge(
        life: &mut Life,
        bridge: &[[f64; 2]],
        resident: usize,
        day: u32,
        hour: f32,
    ) -> bool {
        let time = life.time_of(day, hour);
        let at = life.moment(resident, time).at;
        let p = DVec2::new(f64::from(at.x), f64::from(at.y));
        let mut odd = false;
        for (k, a) in bridge.iter().enumerate() {
            let b = bridge[(k + 1) % bridge.len()];
            if (a[1] > p.y) != (b[1] > p.y)
                && p.x < a[0] + (p.y - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
            {
                odd = !odd;
            }
        }
        odd
    }

    #[test]
    fn somebody_is_on_the_bridge_at_every_hour_and_nobody_misses_a_meal() {
        let (mut life, bridge) = life();
        let crew = life.village().residents.len();
        for day in 1..=3 {
            let mut empty = Vec::new();
            for quarter in 0..96_u8 {
                let hour = f32::from(quarter) * 0.25;
                let on = (0..crew)
                    .filter(|&r| on_bridge(&mut life, &bridge, r, day, hour))
                    .count();
                if on == 0 {
                    empty.push(hour);
                }
            }
            assert!(
                empty.is_empty(),
                "day {day}: nobody on the bridge at {empty:?}"
            );
            for resident in 0..crew {
                let diary = life.diary(resident, life.time_of(day, 12.0)).join("\n");
                let meals = diary.matches("at a meal").count();
                assert!(
                    meals >= 2,
                    "{} has {meals} meals on day {day}:\n{diary}",
                    life.village().residents[resident].name
                );
            }
        }
    }

    #[test]
    fn the_cook_cooks_at_the_galley_before_every_meal() {
        let (mut life, _) = life();
        let cook = life
            .village()
            .residents
            .iter()
            .position(|resident| resident.calling == "cook")
            .expect("the station has a cook");
        for day in 1..=3 {
            let diary = life.diary(cook, life.time_of(day, 12.0)).join("\n");
            assert_eq!(
                diary.matches("cooking at the galley").count(),
                3,
                "day {day}:\n{diary}"
            );
        }
    }

    /// A tool is in one pair of hands for the whole of a stay, at the reactor, in
    /// engineering and anywhere else, midnight or not, and never in two at once.
    #[test]
    fn a_tool_stays_in_one_pair_of_hands_for_a_whole_stay_across_midnight() {
        use ashlar_people_life::StepKind;
        let (mut life, _) = life();
        let crew = life.village().residents.len();
        let mut checked = 0;
        for day in 1..=3 {
            let mut held: Vec<(f64, f64, usize, u16, String)> = Vec::new();
            for resident in 0..crew {
                let plan = life.plan_at(resident, life.time_of(day, 12.0));
                for step in &plan.steps {
                    let StepKind::Stay { place, doing, .. } = &step.kind else {
                        continue;
                    };
                    let tools = &life.village().places[usize::from(*place)].tools;
                    if !tools.iter().any(|tool| tool.doing == *doing) || step.end - step.start < 4.0
                    {
                        continue;
                    }
                    let day_length = 24.0 * f64::from(SECONDS_PER_HOUR);
                    let midnight = (step.start / day_length).ceil() * day_length;
                    let mut times = vec![
                        step.start + 1.0,
                        f64::midpoint(step.start, step.end),
                        step.end - 1.0,
                    ];
                    if midnight > step.start + 1.0 && midnight < step.end - 1.0 {
                        times.extend([midnight - 0.5, midnight + 0.5]);
                    }
                    let takes: Vec<bool> = times
                        .iter()
                        .map(|&time| life.takes_tool(resident, time))
                        .collect();
                    assert!(
                        takes.iter().all(|&t| t == takes[0]),
                        "{} at {} from {}: {takes:?}",
                        life.village().residents[resident].name,
                        life.village().places[usize::from(*place)].name,
                        ashlar_people_life::clock(life.hour_at(step.start)),
                    );
                    if takes[0] {
                        held.push((step.start, step.end, resident, *place, doing.to_string()));
                    }
                    checked += 1;
                }
            }
            for (k, a) in held.iter().enumerate() {
                for b in &held[k + 1..] {
                    assert!(
                        !(a.3 == b.3 && a.4 == b.4 && a.0 < b.1 && b.0 < a.1),
                        "two hold the tool for {} at once: {a:?} {b:?}",
                        a.4
                    );
                }
            }
        }
        assert!(checked > 10, "only {checked} stays at a tool");
    }

    #[test]
    #[ignore = "prints the crew's day, to read"]
    fn print_a_day() {
        let (mut life, _) = life();
        for resident in 0..life.village().residents.len() {
            let about = life.village().residents[resident].clone();
            println!("== {} the {}", about.name, about.calling);
            for line in life.diary(resident, life.time_of(1, 12.0)) {
                println!("  {line}");
            }
        }
    }
}
