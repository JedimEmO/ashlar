//! How full the settlement is: each room of each generated house, each yard,
//! the common and each street, measured from the buildings the content step
//! cooks, with nothing rendered.
//!
//! A room that reads bare in a still reads bare in these numbers first: few
//! things on its floor for its area, long runs of wall with nothing against
//! them below head height, and furniture tops with nothing on them. The
//! figures come from the houses [`House::new`](crate::houses::House::new)
//! generates and dresses for the content step, so they are the step's own
//! rooms and not a second dressing of them. `just populated` prints them as
//! a table, and the `populated` test holds floors under them.
//!
//! What each figure counts:
//!
//! - *floor things*: things standing on the floor, by the rules or by hand;
//!   not on furniture, not hung on a wall, not on a sill.
//! - *wall*: the room line less its doors and windows. A metre of it
//!   *carries* something when a piece of furniture, or a thing on the floor
//!   or the wall that starts below [`LOW_BAND`], stands within [`AGAINST`] of
//!   it. The *longest empty run* goes round corners and stops at a door, a
//!   window or anything against the wall.
//! - *surfaces*: the furniture's surfaces things stand on, a table's top or a
//!   bookcase's shelf; *filled* is how many hold at least one thing.
//! - *loose* and *merged*: things drawn from a file of their own, which the
//!   game can take, and things merged into the room.
//! - *triangles* and *bytes*, when the structures are cooked
//!   ([`costs`]): at the nearest level, a room's pieces and its loose
//!   things. A room's bytes are its share of the house file, by its share of
//!   the vertex and index bytes at the nearest level, and its loose things'
//!   files. A structure's row has its file and its things' files.
//!
//! A yard's wall is its house's outer wall less the doors; its fence is not
//! counted, since a fence is meant to run bare. The common and the streets
//! have no area or wall to measure, so they count their things and costs.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::num::NonZeroUsize;

use anyhow::{Context, Result};
use ashlar::furnish::FurnishRoom;
use ashlar::{CookedBuilding, CookedIndices, ZoneId};
use ashlar_content::{Content, ThingWritten};
use ashlar_showcase::things::{Style, rules};
use ashlar_things::{Kit, Placement};

use crate::houses::{self, FLOOR_ABOVE_PAD, House};
use crate::{Flattened, Selected, flatten, streets, structure_path, write_structures, yards};

/// How high the band of wall is that a thing must start in to carry it,
/// metres over the floor: a picture at eye height counts, a shelf near the
/// ceiling does not.
pub const LOW_BAND: f64 = 2.0;

/// How far from the wall a thing may stand and still carry it, metres.
pub const AGAINST: f64 = 0.3;

/// The length of wall the measure walks in one step, metres.
const STEP: f64 = 0.01;

/// The bytes a vertex takes in the GPU layout the cooked file uploads.
const VERTEX_BYTES: usize = 32;

/// How full one room, yard or outdoor structure is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fill {
    /// The structure's key: `house-stone`, `house-stone-yard`, `common`.
    pub structure: String,
    /// The room's id, or `-` for a whole structure.
    pub room: String,
    /// The room's kind in lower case (`kitchen`), or `house`, `yard`,
    /// `common` or `street`.
    pub kind: String,
    /// Who lives there, by occupation, or `-`.
    pub household: String,
    /// Floor area in square metres; for a yard its parcel less the house; 0
    /// where there is none to measure.
    pub area: f64,
    /// Things standing on the floor or the ground.
    pub floor_things: usize,
    /// Metres of wall measured.
    pub wall: f64,
    /// Metres of it that carry something below [`LOW_BAND`].
    pub covered: f64,
    /// The longest run of wall that carries nothing, metres.
    pub longest_empty: f64,
    /// Furniture surfaces things can stand on.
    pub surfaces: usize,
    /// Of those, the ones that hold at least one thing.
    pub filled: usize,
    /// Things drawn from a file of their own.
    pub loose: usize,
    /// Things merged into the structure.
    pub merged: usize,
    /// What it costs, once [`costs`] has cooked it.
    pub cost: Option<Cost>,
}

/// What a room or a structure costs to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    /// Triangles at the nearest level, its loose things' included.
    pub triangles: usize,
    /// Bytes, as the module documentation says.
    pub bytes: usize,
}

impl Fill {
    /// Floor things per square metre, or `None` with no area.
    #[must_use]
    pub fn density(&self) -> Option<f64> {
        #[expect(clippy::cast_precision_loss, reason = "a room's things")]
        (self.area > 0.0).then(|| self.floor_things as f64 / self.area)
    }

    /// The share of the wall that carries something, or `None` with no wall.
    #[must_use]
    pub fn wall_share(&self) -> Option<f64> {
        (self.wall > 0.0).then(|| self.covered / self.wall)
    }

    /// The share of the furniture surfaces that hold something, or `None`
    /// with none.
    #[must_use]
    pub fn surface_share(&self) -> Option<f64> {
        #[expect(clippy::cast_precision_loss, reason = "a room's surfaces")]
        (self.surfaces > 0).then(|| self.filled as f64 / self.surfaces as f64)
    }
}

/// The plan quads of the things among `placements` that carry a wall: on the
/// floor, the ground or a wall, starting under `floor` + [`LOW_BAND`], and
/// standing up from it; a rug lies flat and carries no wall.
fn wall_things(placements: &[&Placement], kit: &Kit, floor: f64) -> Vec<[[f64; 2]; 4]> {
    placements
        .iter()
        .filter(|placement| placement.host.is_none() && !on_sill(placement))
        .filter(|placement| placement.pose.translation.y - floor < LOW_BAND)
        .filter(|placement| {
            kit.get(&placement.family)
                .is_some_and(|family| family.footprint(&placement.request)[1] > FLAT_THING)
        })
        .filter_map(|placement| houses::plan_quad(placement, kit))
        .collect()
}

/// A thing this low or lower lies flat, metres: a rug, a mat.
const FLAT_THING: f64 = 0.05;

/// Whether a placement stands on a window's sill.
fn on_sill(placement: &Placement) -> bool {
    placement.id.as_str().contains("/sill-")
}

/// Whether a placement stands on the floor: not on a host, a wall or a sill.
fn on_floor(placement: &Placement) -> bool {
    placement.host.is_none() && !on_sill(placement) && !placement.id.as_str().contains("/wall/")
}

/// The area of a ring, unsigned.
#[must_use]
pub fn area(ring: &[[f64; 2]]) -> f64 {
    0.5 * signed_twice(ring).abs()
}

fn signed_twice(ring: &[[f64; 2]]) -> f64 {
    (0..ring.len())
        .map(|k| {
            let [a, b] = [ring[k], ring[(k + 1) % ring.len()]];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// How much of `ring`'s length carries something: the metres measured, the
/// metres covered and the longest empty run.
///
/// `openings` are `(middle, width)` on the ring; their length is neither
/// wall nor empty, and an empty run stops at one. A `quad` covers the stretch
/// of an edge its corners span when its nearest corner is within
/// [`AGAINST`] in front of the edge and no corner is more than 0.1 m behind
/// it. A run that reaches a corner goes on along the next edge.
#[must_use]
pub fn wall_cover(
    ring: &[[f64; 2]],
    openings: &[([f64; 2], f64)],
    quads: &[[[f64; 2]; 4]],
) -> (f64, f64, f64) {
    #[derive(Clone, Copy, PartialEq)]
    enum Cell {
        Opening,
        Covered,
        Empty,
    }
    let inward = if signed_twice(ring) >= 0.0 { 1.0 } else { -1.0 };
    let mut cells: Vec<(Cell, f64)> = Vec::new();
    for k in 0..ring.len() {
        let [start, end] = [ring[k], ring[(k + 1) % ring.len()]];
        let along = [end[0] - start[0], end[1] - start[1]];
        let length = along[0].hypot(along[1]);
        if length < 1e-6 {
            continue;
        }
        let dir = [along[0] / length, along[1] / length];
        let into = [-dir[1] * inward, dir[0] * inward];
        // A point as (metres along the edge, metres into the room from it).
        let local = |point: [f64; 2]| {
            let off = [point[0] - start[0], point[1] - start[1]];
            (
                off[0] * dir[0] + off[1] * dir[1],
                off[0] * into[0] + off[1] * into[1],
            )
        };
        let mut gaps: Vec<[f64; 2]> = Vec::new();
        for (at, width) in openings {
            let (along, out) = local(*at);
            if out.abs() < 0.15 && along > -0.05 && along < length + 0.05 {
                gaps.push([along - 0.5 * width, along + 0.5 * width]);
            }
        }
        let mut spans: Vec<[f64; 2]> = Vec::new();
        for quad in quads {
            let corners = quad.map(local);
            let near = corners.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
            let far = corners
                .iter()
                .map(|c| c.1)
                .fold(f64::NEG_INFINITY, f64::max);
            if near > AGAINST || far < -0.1 {
                continue;
            }
            let low = corners.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
            let high = corners
                .iter()
                .map(|c| c.0)
                .fold(f64::NEG_INFINITY, f64::max);
            if high > 0.0 && low < length {
                spans.push([low, high]);
            }
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a wall's centimetres"
        )]
        let steps = (length / STEP).ceil().max(1.0) as usize;
        #[expect(clippy::cast_precision_loss, reason = "a wall's centimetres")]
        let size = length / steps as f64;
        for step in 0..steps {
            #[expect(clippy::cast_precision_loss, reason = "a wall's centimetres")]
            let mid = (step as f64 + 0.5) * size;
            let inside = |span: &[f64; 2]| mid >= span[0] && mid <= span[1];
            let cell = if gaps.iter().any(inside) {
                Cell::Opening
            } else if spans.iter().any(inside) {
                Cell::Covered
            } else {
                Cell::Empty
            };
            cells.push((cell, size));
        }
    }
    let wall: f64 = cells
        .iter()
        .filter(|(cell, _)| *cell != Cell::Opening)
        .map(|(_, size)| size)
        .sum();
    let covered: f64 = cells
        .iter()
        .filter(|(cell, _)| *cell == Cell::Covered)
        .map(|(_, size)| size)
        .sum();
    // The longest run of empty cells, round the ring: start after a cell
    // that is not empty, so a run across the ring's first vertex is one run.
    let longest = match cells.iter().position(|(cell, _)| *cell != Cell::Empty) {
        None => wall,
        Some(start) => {
            let (mut best, mut run) = (0.0_f64, 0.0_f64);
            for k in 0..cells.len() {
                let (cell, size) = cells[(start + k) % cells.len()];
                if cell == Cell::Empty {
                    run += size;
                    best = best.max(run);
                } else {
                    run = 0.0;
                }
            }
            best
        }
    };
    (wall, covered, longest)
}

/// Each room of `house`, measured. The stair core is left out: it holds a
/// pendant and nothing else, by design.
#[must_use]
pub fn rooms(house: &House) -> Vec<Fill> {
    let kit = rules::household_kit(Style::Village, &house.household);
    let parts: BTreeMap<&str, &ashlar::Part> = house
        .furnished
        .parts
        .iter()
        .map(|part| (part.id.as_str(), part))
        .collect();
    let filled: BTreeSet<(&str, &str)> = house
        .placements
        .iter()
        .filter_map(|p| Some((p.host.as_deref()?, p.socket.as_deref()?)))
        .collect();
    let mut out = Vec::new();
    for room in houses::rooms(house) {
        if room.kind == ashlar::furnish::RoomKind::Stair {
            continue;
        }
        out.push(room_fill(house, &room, &kit, &parts, &filled));
    }
    out
}

/// One room of `house`, measured.
fn room_fill(
    house: &House,
    room: &FurnishRoom,
    kit: &Kit,
    parts: &BTreeMap<&str, &ashlar::Part>,
    filled: &BTreeSet<(&str, &str)>,
) -> Fill {
    let placements: Vec<&Placement> = house
        .placements
        .iter()
        .filter(|p| p.room.as_deref() == Some(room.id.as_str()))
        .collect();
    let placed = house
        .furnished
        .rooms
        .iter()
        .filter(|each| each.id == room.id)
        .flat_map(|each| &each.placed);
    let mut quads: Vec<[[f64; 2]; 4]> = Vec::new();
    let (mut surfaces, mut full) = (0, 0);
    for item in placed {
        quads.push(item.footprint);
        let Some(part) = parts.get(item.part.as_str()) else {
            continue;
        };
        for socket in part.sockets.iter().filter(|s| s.surface.is_some()) {
            surfaces += 1;
            if filled.contains(&(item.instance.as_str(), socket.id.as_str())) {
                full += 1;
            }
        }
    }
    quads.extend(wall_things(&placements, kit, room.floor));
    let openings: Vec<([f64; 2], f64)> = room.openings.iter().map(|o| (o.at, o.width)).collect();
    let (wall, covered, longest_empty) = wall_cover(&room.ring, &openings, &quads);
    let loose = house
        .building
        .things()
        .iter()
        .filter(|thing| thing.room.as_deref() == Some(room.id.as_str()))
        .count();
    Fill {
        structure: house.site.id.to_owned(),
        room: room.id.clone(),
        kind: format!("{:?}", room.kind).to_lowercase(),
        household: house.household.occupation.clone(),
        area: area(&room.ring),
        floor_things: placements.iter().filter(|p| on_floor(p)).count(),
        wall,
        covered,
        longest_empty,
        surfaces,
        filled: full,
        loose,
        merged: placements.len().saturating_sub(loose),
        cost: None,
    }
}

/// A yard, measured: its parcel less the house for area, the things on its
/// ground, and its house's outer wall less the doors.
#[must_use]
pub fn yard(yard: &yards::Yard) -> Fill {
    let kit = yards::yard_kit(&yard.household);
    let placements: Vec<&Placement> = yard.placements.iter().collect();
    let quads = wall_things(&placements, &kit, FLOOR_ABOVE_PAD);
    let openings: Vec<([f64; 2], f64)> = yard.lot.doors.iter().map(|d| (d.at, d.width)).collect();
    let (wall, covered, longest_empty) = wall_cover(&yard.lot.house, &openings, &quads);
    let loose = yard.building.things().len();
    Fill {
        structure: yard.plan.id.to_owned(),
        room: "-".into(),
        kind: "yard".into(),
        household: yard.household.occupation.clone(),
        area: (area(&yard.lot.parcel) - area(&yard.lot.house)).max(0.0),
        floor_things: placements.iter().filter(|p| on_floor(p)).count(),
        wall,
        covered,
        longest_empty,
        loose,
        merged: placements.len().saturating_sub(loose),
        ..Fill::default()
    }
}

/// The common or a street: its things, loose and merged.
#[must_use]
pub fn outdoor(built: &streets::Built) -> Fill {
    let loose = built.building.things().len();
    Fill {
        structure: built.id.clone(),
        room: "-".into(),
        kind: if built.id == streets::COMMON {
            "common".into()
        } else {
            "street".into()
        },
        household: "-".into(),
        floor_things: built.placements.iter().filter(|p| on_floor(p)).count(),
        loose,
        merged: built.placements.len().saturating_sub(loose),
        ..Fill::default()
    }
}

/// Every room, yard and outdoor structure of `selected`, measured, houses
/// first in the order of [`houses::SITES`], each followed by a row for the
/// whole house.
#[must_use]
pub fn measure(selected: &Selected) -> Vec<Fill> {
    let mut out = Vec::new();
    for house in &selected.houses {
        if !selected.buildings.contains_key(house.site.id) {
            continue;
        }
        let rooms = rooms(house);
        let whole = Fill {
            structure: house.site.id.to_owned(),
            room: "-".into(),
            kind: "house".into(),
            household: house.household.occupation.clone(),
            area: rooms.iter().map(|room| room.area).sum(),
            floor_things: rooms.iter().map(|room| room.floor_things).sum(),
            wall: rooms.iter().map(|room| room.wall).sum(),
            covered: rooms.iter().map(|room| room.covered).sum(),
            longest_empty: rooms.iter().map(|r| r.longest_empty).fold(0.0, f64::max),
            surfaces: rooms.iter().map(|room| room.surfaces).sum(),
            filled: rooms.iter().map(|room| room.filled).sum(),
            loose: house.building.things().len(),
            merged: house
                .placements
                .len()
                .saturating_sub(house.building.things().len()),
            cost: None,
        };
        out.extend(rooms);
        out.push(whole);
    }
    out.extend(selected.yards.iter().map(yard));
    out.extend(selected.streets.iter().map(outdoor));
    out
}

/// Cook `selected` under `content`'s root as the content step cooks it, and
/// fill in each row's [`Cost`]. With the content step's cache a structure it
/// cooked replays in a moment; one that changed is meshed again. The
/// structures cook `jobs` at once ([`crate::cook_jobs`]).
///
/// # Errors
///
/// A structure that does not flatten or cook, or a written file that does
/// not read back.
pub fn costs(
    content: &Content,
    selected: &Selected,
    fills: &mut [Fill],
    jobs: NonZeroUsize,
) -> Result<()> {
    let (_, definitions) = crate::materials();
    let Flattened {
        structures, things, ..
    } = flatten(
        selected.buildings.clone(),
        selected.things.clone(),
        &definitions,
    )?;
    let written: BTreeMap<String, ThingWritten> = content
        .write_things(&things)
        .context("cooking the things")?
        .into_iter()
        .map(|thing| (thing.path.clone(), thing))
        .collect();
    write_structures(content, &structures, &selected.props, jobs)?;
    for key in structures.keys() {
        let path = structure_path(key);
        let bytes =
            std::fs::read(content.root().join(&path)).with_context(|| format!("reading {path}"))?;
        let cooked = CookedBuilding::read(&bytes).with_context(|| format!("reading {path}"))?;
        let by_room = room_costs(&cooked, bytes.len(), &written);
        for fill in fills.iter_mut().filter(|fill| fill.structure == *key) {
            fill.cost = by_room.get(fill.room.as_str()).copied();
        }
    }
    Ok(())
}

/// Each room's cost in `cooked`, a file of `file_bytes`, and the whole
/// file's under `-`.
fn room_costs(
    cooked: &CookedBuilding,
    file_bytes: usize,
    things: &BTreeMap<String, ThingWritten>,
) -> BTreeMap<String, Cost> {
    let mesh_bytes = |mesh: &ashlar::CookedMesh| {
        let index = match mesh.indices {
            CookedIndices::U16(_) => 2,
            CookedIndices::U32(_) => 4,
        };
        mesh.positions.len() * VERTEX_BYTES + mesh.indices.len() * index
    };
    let mut triangles: BTreeMap<String, usize> = BTreeMap::new();
    let mut meshes: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    for piece in cooked.pieces(0) {
        let room = match &piece.zone {
            ZoneId::Room(room) => room.clone(),
            ZoneId::Exterior => "-".to_owned(),
        };
        let Some(mesh) = cooked.meshes.get(piece.mesh as usize) else {
            continue;
        };
        *triangles.entry(room.clone()).or_default() += mesh.indices.len() / 3;
        meshes.entry(room).or_default().insert(piece.mesh);
    }
    let level_bytes = |set: &BTreeSet<u32>| -> usize {
        set.iter()
            .filter_map(|mesh| cooked.meshes.get(*mesh as usize))
            .map(mesh_bytes)
            .sum()
    };
    let all: BTreeSet<u32> = meshes.values().flatten().copied().collect();
    let total = level_bytes(&all).max(1);
    let mut out: BTreeMap<String, Cost> = BTreeMap::new();
    for (room, set) in &meshes {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a share of a file of a few megabytes"
        )]
        let share = (file_bytes as f64 * level_bytes(set) as f64 / total as f64) as usize;
        let cost = out.entry(room.clone()).or_default();
        cost.triangles += triangles.get(room).copied().unwrap_or(0);
        cost.bytes += share;
    }
    let mut files: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for thing in &cooked.things {
        let Some(written) = things.get(&thing.asset) else {
            continue;
        };
        let room = thing.room.clone().unwrap_or_else(|| "-".to_owned());
        out.entry(room.clone()).or_default().triangles +=
            written.triangles.first().copied().unwrap_or(0);
        files.entry(room).or_default().insert(thing.asset.as_str());
    }
    let mut whole = Cost {
        triangles: out.values().map(|cost| cost.triangles).sum(),
        bytes: file_bytes,
    };
    let mut every: BTreeSet<&str> = BTreeSet::new();
    for (room, set) in &files {
        let bytes: usize = set.iter().map(|path| things[*path].bytes).sum();
        if room != "-" {
            out.entry(room.clone()).or_default().bytes += bytes;
        }
        every.extend(set);
    }
    whole.bytes += every.iter().map(|path| things[*path].bytes).sum::<usize>();
    out.insert("-".to_owned(), whole);
    out
}

/// The rows as a table, one line a row, with a header.
#[must_use]
pub fn table(fills: &[Fill]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{:<18} {:<16} {:<9} {:<11} {:>6} {:>5} {:>5} {:>6} {:>5} {:>6} {:>8} {:>5} {:>6} {:>8} {:>8}",
        "structure",
        "room",
        "kind",
        "household",
        "m2",
        "floor",
        "/m2",
        "wall m",
        "<2m",
        "empty",
        "surfaces",
        "loose",
        "merged",
        "tris",
        "KB"
    );
    let share =
        |value: Option<f64>| value.map_or_else(|| "-".into(), |v| format!("{:.0}%", v * 100.0));
    for fill in fills {
        let (tris, kb) = fill.cost.map_or_else(
            || ("-".to_owned(), "-".to_owned()),
            |cost| {
                #[expect(clippy::cast_precision_loss, reason = "kilobytes to one place")]
                let kb = cost.bytes as f64 / 1000.0;
                (cost.triangles.to_string(), format!("{kb:.1}"))
            },
        );
        let surfaces = if fill.surfaces > 0 {
            format!("{}/{}", fill.filled, fill.surfaces)
        } else {
            "-".to_owned()
        };
        let metres = |value: f64, has: bool| {
            if has {
                format!("{value:.1}")
            } else {
                "-".to_owned()
            }
        };
        let _ = writeln!(
            out,
            "{:<18} {:<16} {:<9} {:<11} {:>6} {:>5} {:>5} {:>6} {:>5} {:>6} {:>8} {:>5} {:>6} {:>8} {:>8}",
            fill.structure,
            fill.room,
            fill.kind,
            fill.household,
            metres(fill.area, fill.area > 0.0),
            fill.floor_things,
            fill.density()
                .map_or_else(|| "-".into(), |d| format!("{d:.2}")),
            metres(fill.wall, fill.wall > 0.0),
            share(fill.wall_share()),
            metres(fill.longest_empty, fill.wall > 0.0),
            surfaces,
            fill.loose,
            fill.merged,
            tris,
            kb
        );
    }
    out
}

/// The rows as a JSON array, one object a row; a figure there is none of is
/// `null`.
#[must_use]
pub fn json(fills: &[Fill]) -> String {
    let number = |value: Option<f64>| value.map_or_else(|| "null".into(), |v| format!("{v:.4}"));
    let rows: Vec<String> = fills
        .iter()
        .map(|fill| {
            format!(
                "{{\"structure\":\"{}\",\"room\":\"{}\",\"kind\":\"{}\",\"household\":\"{}\",\
                 \"area\":{},\"floor_things\":{},\"per_m2\":{},\"wall\":{},\"wall_share\":{},\
                 \"longest_empty\":{},\"surfaces\":{},\"filled\":{},\"surface_share\":{},\
                 \"loose\":{},\"merged\":{},\"triangles\":{},\"bytes\":{}}}",
                fill.structure,
                fill.room,
                fill.kind,
                fill.household,
                number((fill.area > 0.0).then_some(fill.area)),
                fill.floor_things,
                number(fill.density()),
                number((fill.wall > 0.0).then_some(fill.wall)),
                number(fill.wall_share()),
                number((fill.wall > 0.0).then_some(fill.longest_empty)),
                fill.surfaces,
                fill.filled,
                number(fill.surface_share()),
                fill.loose,
                fill.merged,
                fill.cost
                    .map_or_else(|| "null".into(), |c| c.triangles.to_string()),
                fill.cost
                    .map_or_else(|| "null".into(), |c| c.bytes.to_string()),
            )
        })
        .collect();
    format!("[\n{}\n]", rows.join(",\n"))
}

/// Each room of a station `section`, measured as a house's rooms are, with
/// the kit's fittings standing in for furniture: what stands on the floor
/// against a wall carries it, and a fitting with a surface (a desk, a shelf)
/// counts among the surfaces. A corridor is a way through, so its row counts
/// its floor and the things on it and leaves its wall unmeasured.
#[must_use]
pub fn station(section: &crate::station::Section) -> Vec<Fill> {
    let kit = crate::station::crew::kit();
    let parts: BTreeMap<&str, &ashlar::Part> = section
        .building
        .recipe()
        .parts
        .iter()
        .map(|part| (part.id.as_str(), part))
        .collect();
    let filled: BTreeSet<(&str, &str)> = section
        .placements
        .iter()
        .filter_map(|p| Some((p.host.as_deref()?, p.socket.as_deref()?)))
        .collect();
    let furnished = ashlar_showcase::parametric::hand_furnished(&section.building, &section.rooms);
    let mut out = Vec::new();
    for (room, placed) in section.rooms.iter().zip(&furnished) {
        let placements: Vec<&Placement> = section
            .placements
            .iter()
            .filter(|p| p.room.as_deref() == Some(room.id.as_str()))
            .collect();
        let mut quads: Vec<[[f64; 2]; 4]> = placed.placed.iter().map(|i| i.footprint).collect();
        let (surfaces, full) = fitting_surfaces(section, room, &parts, &filled);
        quads.extend(wall_things(&placements, &kit, room.floor));
        let openings: Vec<([f64; 2], f64)> =
            room.openings.iter().map(|o| (o.at, o.width)).collect();
        let corridor = room.kind == ashlar::furnish::RoomKind::Hall;
        let (wall, covered, longest_empty) = if corridor {
            (0.0, 0.0, 0.0)
        } else {
            wall_cover(&room.ring, &openings, &quads)
        };
        let loose = section
            .building
            .things()
            .iter()
            .filter(|thing| thing.room.as_deref() == Some(room.id.as_str()))
            .count();
        let household = section
            .crew
            .iter()
            .find(|(id, _)| *id == room.id)
            .map_or_else(|| "-".to_owned(), |(_, h)| h.occupation.clone());
        out.push(Fill {
            structure: section.id.to_owned(),
            room: room.id.clone(),
            kind: format!("{:?}", room.kind).to_lowercase(),
            household,
            area: area(&room.ring),
            floor_things: placements.iter().filter(|p| on_floor(p)).count(),
            wall,
            covered,
            longest_empty,
            surfaces,
            filled: full,
            loose,
            merged: placements.len().saturating_sub(loose),
            cost: None,
        });
    }
    out
}

/// The surfaces of `section`'s fittings in `room`, and how many of them
/// hold something: every socket with a surface on a kit part whose socket
/// stands over the room's floor. A station's desk and shelf are on a wall
/// and off the floor, so they are not among the furnisher's pieces that
/// stand on it, and are counted here wherever they hang.
fn fitting_surfaces(
    section: &crate::station::Section,
    room: &FurnishRoom,
    parts: &BTreeMap<&str, &ashlar::Part>,
    filled: &BTreeSet<(&str, &str)>,
) -> (usize, usize) {
    let (mut surfaces, mut full) = (0, 0);
    for instance in &section.building.recipe().instances {
        let Some(part) = parts.get(instance.part.as_str()) else {
            continue;
        };
        if part.id.starts_with("thing:") {
            continue;
        }
        for socket in part.sockets.iter().filter(|s| s.surface.is_some()) {
            let at = instance.pose.compose(socket.pose).translation;
            let above = at.y - room.floor;
            if !(0.0..=room.height).contains(&above) || !in_ring(&room.ring, [at.x, at.z]) {
                continue;
            }
            surfaces += 1;
            if filled.contains(&(instance.id.as_str(), socket.id.as_str())) {
                full += 1;
            }
        }
    }
    (surfaces, full)
}

/// Whether `point` lies inside `ring`, by the crossings of a ray along `+X`.
fn in_ring(ring: &[[f64; 2]], point: [f64; 2]) -> bool {
    let mut inside = false;
    for (k, a) in ring.iter().enumerate() {
        let b = ring[(k + 1) % ring.len()];
        if (a[1] > point[1]) != (b[1] > point[1]) {
            let x = a[0] + (point[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if point[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Cook the built station `sections` under `content`'s root as the station's
/// step cooks them, and fill in each row of `fills` with its [`Cost`], the
/// section's whole under its `-` row.
///
/// # Errors
///
/// A section that does not flatten or cook, or a written file that does not
/// read back.
pub fn station_costs(
    content: &Content,
    sections: &[crate::station::Section],
    fills: &mut [Fill],
    jobs: NonZeroUsize,
) -> Result<()> {
    let (paths, things) = crate::station::cook_sections(content, sections, jobs)?;
    let written: BTreeMap<String, ThingWritten> = things
        .into_iter()
        .map(|thing| (thing.path.clone(), thing))
        .collect();
    for (key, path) in paths {
        let bytes =
            std::fs::read(content.root().join(&path)).with_context(|| format!("reading {path}"))?;
        let cooked = CookedBuilding::read(&bytes).with_context(|| format!("reading {path}"))?;
        let by_room = room_costs(&cooked, bytes.len(), &written);
        for fill in fills.iter_mut().filter(|fill| fill.structure == key) {
            fill.cost = by_room.get(fill.room.as_str()).copied();
        }
    }
    Ok(())
}
