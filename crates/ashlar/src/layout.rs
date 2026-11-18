//! Generated buildings from a lot and a program.
//!
//! [`generate`] turns a [`LotSpec`] (a footprint, a storey count, the rooms each storey wants
//! and a roof) into an ordinary validated [`Building`]: a [`Floorplan`] of polygon rooms, a
//! stair core stacked through every storey, doors on a spanning tree from the street door,
//! windows where the facade grammar puts its bays, a plinth and string courses, and a
//! [`FootprintRoof`](crate::roof::FootprintRoof) over it all. Nothing new reaches the recipe;
//! the building is what an author could have written by hand.
//!
//! ```
//! use ashlar::layout::{generate, seeded_spec};
//!
//! let generated = generate(&seeded_spec(7))?;
//! assert!(!generated.building.rooms().is_empty());
//! # Ok::<(), ashlar::ValidationError>(())
//! ```
//!
//! The building comes back in its principal frame: the footprint turned so its longest edge
//! lies along an axis, with its bounds starting at the origin. Partitions run along `x` and `z`
//! in that frame, so they meet at right angles however the lot is turned, and
//! [`GeneratedBuilding::frame`] puts the building back on its lot.
//!
//! What it does not do, in this pass: holes in a footprint (a courtyard) are refused, every
//! storey shares the footprint, there is one U-switchback core, and a requested adjacency is a
//! wish, kept where two rooms share a wall long enough for a door and reported otherwise. Room
//! areas follow the weights roughly: a cut snaps to 5 cm, keeps clear of corners and the street
//! door, and may be abandoned, in which case the requests share one room.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "storey and room counts are small integers, and band heights over a storey height are positive"
)]
#![allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "the solver's steps read in order, and plan geometry reads best in its own letters"
)]

mod core;
mod dress;
mod graph;
mod lots;
mod openings;
mod partition;

use std::collections::{BTreeMap, BTreeSet};

use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

pub use self::graph::{LinkKind, RoomEnd, RoomGraph, RoomLink, room_graph};
pub use self::lots::{LotFamily, seeded_lot, seeded_spec};

use self::core::{Core, CoreShape};
use self::openings::{Doors, PlanRoom};
use self::partition::{Context, Grid, rect_ring};
use crate::facade::{
    EdgeRows, FacadeEdge, FacadeGrammar, Module, ModuleWidth, Row, Term, Tier, TierCount,
};
use crate::floorplan::{Cutout, DoorSpec, Floorplan, StoreyPlan, WindowSpec, wall_runs};
use crate::footprint::{Footprint, ring_area};
use crate::roof::RoofSpec;
use crate::{Building, Instance, MergeGroup, Pose, ValidationError};

/// Exterior wall thickness: `Floorplan`'s default, and the roof's gable walls.
const EXTERIOR: f64 = 0.28;
/// Floor slab thickness.
const SLAB: f64 = 0.2;
/// The street door, `[width, height]`.
const ENTRANCE: [f64; 2] = [1.2, 2.3];
/// A door between rooms, `[width, height]`.
const INNER_DOOR: [f64; 2] = [openings::DOOR_WIDTH, 2.1];
/// A window, `[width, height, sill]`.
const WINDOW: [f64; 3] = [openings::WINDOW_WIDTH, 1.4, 0.9];
/// Most pieces a storey's room line is shared out over.
const MAX_PIECES: usize = 4;
/// Most rooms a storey asks for.
const MAX_ROOMS: usize = 32;
/// Most assignments of requests to pieces tried one by one: four pieces and nine rooms.
const EXHAUSTIVE: usize = 1 << 18;

/// One room a storey asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomRequest {
    /// Unique within its storey; the room is `s{storey}-{id}` in the building.
    pub id: String,
    /// Relative area within its storey.
    pub weight: f64,
    /// The room the street door opens into. Exactly one, on the ground storey.
    #[serde(default)]
    pub entrance: bool,
}

/// The rooms one storey asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreyProgram {
    /// One to 32.
    pub rooms: Vec<RoomRequest>,
}

/// A lot and what to build on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LotSpec {
    /// The building's id, and the prefix of its parts.
    pub id: String,
    /// The outer face of the exterior walls, in the lot's frame. No holes in this pass.
    pub footprint: Footprint,
    /// Outer-ring edge the entrance is on; the longest edge when `None`.
    #[serde(default)]
    pub street_edge: Option<u32>,
    /// Floor to floor, 2.9 to 4.0 m; the slab is 0.2 m, so the clear height is this less 0.2.
    pub storey_height: f64,
    /// Ground first; 1 to 4 storeys.
    pub storeys: Vec<StoreyProgram>,
    /// Pairs of room ids a door should join where they touch.
    #[serde(default)]
    pub adjacent: Vec<[String; 2]>,
    /// The roof asked for.
    pub roof: RoofSpec,
    /// The facade; [`default_facade`] when `None`.
    #[serde(default)]
    pub facade: Option<FacadeGrammar>,
    /// Slot to material key, passed to the building; a slot left out gets a library material.
    #[serde(default)]
    pub materials: BTreeMap<String, String>,
    /// Seeds every choice the solver makes between equals.
    pub seed: u64,
}

/// The slots a generated building names.
pub const SLOTS: [&str; 13] = [
    "facade",
    "reveal",
    "structure",
    "trim",
    "sill",
    "glass",
    "plaster",
    "floor",
    "ceiling",
    "roof",
    "metal",
    "dressing",
    "stair",
];

/// What a slot is bound to when [`LotSpec::materials`] leaves it out.
fn default_material(slot: &str) -> &'static str {
    match slot {
        "structure" | "sill" => "library:formed-concrete",
        "trim" => "library:painted-boards",
        "glass" => "library:glass",
        "floor" | "stair" => "library:wood-floor",
        "roof" => "library:clay-roof-tiles",
        "metal" => "library:steel",
        "dressing" => "library:ashlar-blocks",
        _ => "library:plaster",
    }
}

/// The facade a [`LotSpec`] without one gets.
///
/// Corners take up the slack, bays are 2.7 m with a window in each, and the street edge's
/// ground band centres a 3.4 m entrance between them. An edge too short for two corners is a
/// blank pier. [`generate`] adds the street edge's rows; the grammar does not know which edge
/// that is.
pub fn default_facade(storey_height: f64) -> FacadeGrammar {
    let one = |m: &str| Term::One(m.into());
    let bays = || Term::Repeat {
        module: "bay".into(),
        min: 0,
        max: None,
    };
    FacadeGrammar {
        modules: vec![
            Module {
                id: "corner".into(),
                width: ModuleWidth::Stretch {
                    min: 0.5,
                    max: None,
                },
            },
            Module {
                id: "bay".into(),
                width: ModuleWidth::Fixed(2.7),
            },
            Module {
                id: "entrance".into(),
                width: ModuleWidth::Fixed(3.4),
            },
            Module {
                id: "pier".into(),
                width: ModuleWidth::Stretch {
                    min: 0.0,
                    max: None,
                },
            },
        ],
        rows: vec![
            Row {
                id: "street".into(),
                terms: vec![
                    one("corner"),
                    bays(),
                    one("entrance"),
                    bays(),
                    one("corner"),
                ],
                symmetric: true,
            },
            Row {
                id: "plain".into(),
                terms: vec![one("corner"), bays(), one("corner")],
                symmetric: true,
            },
            Row {
                id: "blank".into(),
                terms: vec![one("pier")],
                symmetric: false,
            },
        ],
        tiers: vec![
            Tier {
                id: "ground".into(),
                height: storey_height,
                count: TierCount::Once,
                rows: EdgeRows {
                    default: vec!["plain".into(), "blank".into()],
                    by_edge: BTreeMap::new(),
                },
            },
            Tier {
                id: "upper".into(),
                height: storey_height,
                count: TierCount::Fill,
                rows: EdgeRows {
                    default: vec!["plain".into(), "blank".into()],
                    by_edge: BTreeMap::new(),
                },
            },
        ],
    }
}

/// A stair as the room graph sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct StairLink {
    /// The stair's instance.
    pub instance: String,
    /// The room it starts in.
    pub lower: String,
    /// The room it arrives in, one storey up.
    pub upper: String,
    /// Building-frame point 0.3 m in front of the first riser, 0.05 m above the lower floor.
    pub foot: DVec3,
    /// Building-frame point 0.3 m past the last nosing, 0.05 m above the upper floor.
    pub head: DVec3,
}

/// A door or window the solver placed.
#[derive(Clone, Debug, PartialEq)]
pub struct DoorOutcome {
    /// The opening's id, and its portal's.
    pub id: String,
    /// The storey it is on.
    pub storey: u32,
    /// The rooms either side; the second is `None` for the street door and a window.
    pub rooms: [Option<String>; 2],
    /// Its centre in the building frame, on the wall's room line.
    pub at: [f64; 2],
}

/// A room the solver made, and how near it came to what was asked.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomOutcome {
    /// The room's id in the building.
    pub id: String,
    /// The storey it is on.
    pub storey: u32,
    /// Its floor, in square metres, measured on the room line.
    pub area: f64,
    /// What its requests' weights asked for. The stair core asks for its own area.
    pub target_area: f64,
    /// The request ids it holds when it holds more than one; empty otherwise.
    pub merged_from: Vec<String>,
}

/// Everything the solver decided that a caller may want to check.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutReport {
    /// Every room, storey by storey.
    pub rooms: Vec<RoomOutcome>,
    /// Every door, street door first.
    pub doors: Vec<DoorOutcome>,
    /// Every window, storey by storey.
    pub windows: Vec<DoorOutcome>,
    /// The stairs, from the ground up.
    pub stair_links: Vec<StairLink>,
    /// Windows the facade asked for that no wall could take.
    pub dropped_windows: Vec<String>,
    /// Requested adjacencies with no wall long enough for a door.
    pub unmet_adjacency: Vec<[String; 2]>,
    /// Why the roof asked for was not built, if it fell back to a hip.
    pub roof_fallback: Option<String>,
}

/// A generated building.
#[derive(Clone, Debug)]
pub struct GeneratedBuilding {
    /// In the building's principal frame: the longest edge along an axis, bounds starting at the origin.
    pub building: Building,
    /// Places the building in the lot's frame: `lot = frame · building`.
    pub frame: Pose,
    /// What the solver decided.
    pub report: LayoutReport,
}

fn refuse(path: impl Into<String>, reason: impl Into<String>) -> ValidationError {
    ValidationError {
        path: path.into(),
        reason: reason.into(),
    }
}

fn under_lot(error: ValidationError) -> ValidationError {
    refuse(format!("lot.{}", error.path), error.reason)
}

/// Snap coordinates that agree to within a micrometre to one value, so an edge meant to lie
/// along an axis does after a turn.
fn snap_coordinates(ring: &[DVec2]) -> Vec<DVec2> {
    let mut out = ring.to_vec();
    for axis in 0..2 {
        let mut order: Vec<usize> = (0..ring.len()).collect();
        order.sort_by(|&a, &b| ring[a][axis].total_cmp(&ring[b][axis]));
        let mut anchor = f64::NAN;
        for i in order {
            let v = ring[i][axis];
            if (v - anchor).abs() > 1e-6 || anchor.is_nan() {
                anchor = v;
            }
            out[i][axis] = anchor;
        }
    }
    out
}

/// Check what a spec asks for before anything is built.
fn validate(spec: &LotSpec) -> Result<(), ValidationError> {
    if !spec.footprint.holes().is_empty() {
        return Err(refuse(
            "lot.footprint",
            "a footprint with holes (a courtyard) is not generated in this pass",
        ));
    }
    let outer = spec.footprint.outer();
    for (i, corner) in outer.iter().enumerate() {
        let angle = spec.footprint.interior_angle(0, i as u32).to_degrees();
        if (angle - 180.0).abs() > 1e-6 && !(60.0 - 1e-9..=300.0 + 1e-9).contains(&angle) {
            return Err(refuse(
                "lot.footprint",
                format!(
                    "the corner at [{:.3}, {:.3}] is {angle:.1} degrees; exterior walls meet at 60 \
                     to 300 degrees",
                    corner.x, corner.y
                ),
            ));
        }
    }
    if !(spec.storey_height.is_finite() && (2.9..=4.0).contains(&spec.storey_height)) {
        return Err(refuse(
            "lot.storey_height",
            format!("storey height {} m is not 2.9 to 4.0 m", spec.storey_height),
        ));
    }
    if !(1..=4).contains(&spec.storeys.len()) {
        return Err(refuse(
            "lot.storeys",
            format!("{} storeys; a lot has 1 to 4", spec.storeys.len()),
        ));
    }
    if let Some(edge) = spec.street_edge
        && edge as usize >= outer.len()
    {
        return Err(refuse(
            "lot.street_edge",
            format!("edge {edge} of a footprint with {} edges", outer.len()),
        ));
    }
    let mut entrances = 0;
    for (s, storey) in spec.storeys.iter().enumerate() {
        let path = format!("lot.storeys[{s}]");
        if storey.rooms.is_empty() {
            return Err(refuse(path, "a storey asks for no rooms"));
        }
        if storey.rooms.len() > MAX_ROOMS {
            return Err(refuse(
                path,
                format!(
                    "{} rooms; a storey has at most {MAX_ROOMS}",
                    storey.rooms.len()
                ),
            ));
        }
        let mut seen = BTreeSet::new();
        for room in &storey.rooms {
            let room_path = format!("{path}.rooms[{}]", room.id);
            let named = !room.id.is_empty()
                && room
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !named || !seen.insert(room.id.as_str()) {
                return Err(refuse(
                    room_path,
                    "a room id is unique in its storey and made of letters, digits, '-' and '_'",
                ));
            }
            if !(room.weight.is_finite() && room.weight > 0.0) {
                return Err(refuse(room_path, "a room's weight is finite and positive"));
            }
            if room.entrance {
                if s != 0 {
                    return Err(refuse(room_path, "the entrance is on the ground storey"));
                }
                entrances += 1;
            }
        }
    }
    if entrances != 1 {
        return Err(refuse(
            "lot.storeys",
            format!("the ground storey has {entrances} entrance rooms; it needs exactly one"),
        ));
    }
    Ok(())
}

/// One storey's plan: its rooms with the requests each holds.
struct StoreyRooms {
    rooms: Vec<PlanRoom>,
    holds: Vec<Vec<usize>>,
}

/// Generate a building on a lot.
///
/// # Errors
///
/// Path `lot.footprint` (holes; an exterior corner outside 60 to 300 degrees; too small for the
/// program), `lot.storeys` (count, empty storey, not exactly one entrance on the ground),
/// `lot.storey_height`, `lot.core` (no place for a stair core), `lot.street_edge`, and anything
/// the floorplan, roof or facade refuse, under `lot.`. Deterministic: the same spec gives the
/// same recipe, byte for byte in RON, on one machine.
pub fn generate(spec: &LotSpec) -> Result<GeneratedBuilding, ValidationError> {
    validate(spec)?;
    let h = spec.storey_height;
    let storeys = spec.storeys.len();

    // 1. The principal frame.
    let theta = spec.footprint.principal_yaw();
    let turned = spec.footprint.transformed(-theta, DVec2::ZERO);
    let turned = snap_coordinates(turned.outer());
    let min = turned.iter().fold(DVec2::MAX, |m, p| m.min(*p));
    let local: Vec<[f64; 2]> = turned.iter().map(|p| (*p - min).to_array()).collect();
    let footprint = Footprint::new(local).map_err(under_lot)?;
    let frame =
        Pose::at((DQuat::from_rotation_y(theta) * DVec3::new(min.x, 0.0, min.y)).to_array())
            .rotated(DQuat::from_rotation_y(theta));
    let outer = footprint.outer().to_vec();
    let n = outer.len();

    // 2. The room line.
    let line = footprint.offset(EXTERIOR).map_err(|e| {
        refuse(
            "lot.footprint",
            format!("too small for its walls: {}", e.reason),
        )
    })?;
    let line = snap_coordinates(line.outer());
    let grid = Grid::of(&line);

    // 3. The street door.
    let street = spec.street_edge.map_or_else(
        || {
            let mut best = (0, 0.0);
            for i in 0..n {
                let length = outer[i].distance(outer[(i + 1) % n]);
                if length > best.1 + 1e-9 {
                    best = (i, length);
                }
            }
            best.0
        },
        |e| e as usize,
    );
    let grammar = spec.facade.clone().unwrap_or_else(|| {
        let mut grammar = default_facade(h);
        grammar.tiers[0].rows.by_edge.insert(
            format!("e{street}"),
            vec!["street".into(), "plain".into(), "blank".into()],
        );
        grammar
    });
    grammar.validate().map_err(under_lot)?;
    let edges: Vec<FacadeEdge> = (0..n)
        .map(|i| {
            FacadeEdge::along(
                format!("e{i}"),
                outer[i].to_array(),
                outer[(i + 1) % n].to_array(),
                0.0,
            )
        })
        .collect();
    let by_tier: BTreeMap<String, Vec<FacadeEdge>> = grammar
        .tiers
        .iter()
        .map(|t| (t.id.clone(), edges.clone()))
        .collect();
    let placements = grammar
        .place(&by_tier, (storeys - 1) as u32)
        .map_err(under_lot)?;
    let edge_dir = |i: usize| (outer[(i + 1) % n] - outer[i]).normalize();
    let inward = |i: usize| {
        let d = edge_dir(i);
        DVec2::new(-d.y, d.x)
    };
    let street_id = format!("e{street}");
    let along_street = placements
        .iter()
        .find(|p| p.tier.band == 0 && p.edge == street_id && p.slot.module == "entrance")
        .map_or_else(
            || outer[street].distance(outer[(street + 1) % n]) * 0.5,
            |p| p.slot.start + p.slot.width * 0.5,
        );
    let door_face = outer[street] + edge_dir(street) * along_street;
    let door = door_face + inward(street) * EXTERIOR;
    let half = ENTRANCE[0] * 0.5;
    let door_span = (
        door - edge_dir(street) * half,
        door + edge_dir(street) * half,
    );

    // 4. The stair core.
    let core = if storeys > 1 {
        Some(self::core::place(
            &line,
            &grid,
            CoreShape::new(h),
            door_span,
            spec.seed,
        )?)
    } else {
        None
    };

    // 5 and 6. Rooms and doors, storey by storey.
    let mut report = LayoutReport::default();
    let mut plans: Vec<StoreyRooms> = Vec::with_capacity(storeys);
    let mut doors: Vec<Vec<(String, openings::PlannedDoor)>> = Vec::with_capacity(storeys);
    // Where the facade's bays put each storey's windows, so cuts keep clear of them.
    let bay_centre = |placement: &crate::facade::Placement| {
        let edge = placement.edge.strip_prefix('e')?.parse::<usize>().ok()?;
        Some((
            (placement.tier.y / h + 1e-9).floor() as usize,
            edge,
            outer[edge]
                + edge_dir(edge) * (placement.slot.start + placement.slot.width * 0.5)
                + inward(edge) * EXTERIOR,
        ))
    };
    let bays: Vec<(usize, usize, DVec2)> = placements
        .iter()
        .filter(|p| p.slot.module == "bay")
        .filter_map(bay_centre)
        .collect();
    for (s, program) in spec.storeys.iter().enumerate() {
        let windows: Vec<DVec2> = bays.iter().filter(|b| b.0 == s).map(|b| b.2).collect();
        let (plan, storey_doors) = plan_storey(
            spec,
            s,
            program,
            &line,
            &grid,
            core.as_ref(),
            door,
            &windows,
            &mut report,
        )?;
        plans.push(plan);
        doors.push(storey_doors);
    }

    // 7. Windows.
    let mut windows: Vec<Vec<WindowSpec>> = vec![Vec::new(); storeys];
    let runs: Vec<Vec<crate::floorplan::WallRun>> = plans
        .iter()
        .map(|p| wall_runs(&openings::room_specs(&p.rooms)).map_err(under_lot))
        .collect::<Result<_, _>>()?;
    for placement in placements.iter().filter(|p| p.slot.module == "bay") {
        let Some((s, _, centre)) = bay_centre(placement) else {
            continue;
        };
        let id = format!(
            "w-{}-{}-{}",
            placement.tier.band, placement.edge, placement.slot.index
        );
        if s >= storeys {
            report.dropped_windows.push(id);
            continue;
        }
        let room = openings::window_room(&runs[s], &line, EXTERIOR, centre);
        let into_core = room
            .as_ref()
            .is_some_and(|r| plans[s].rooms.iter().any(|p| p.core && &p.id == r));
        let Some(room) = room.filter(|_| !into_core) else {
            report.dropped_windows.push(id);
            continue;
        };
        report.windows.push(DoorOutcome {
            id: id.clone(),
            storey: s as u32,
            rooms: [Some(room), None],
            at: centre.to_array(),
        });
        windows[s].push(
            WindowSpec::new(id, centre.to_array()).dimensions(WINDOW[0], WINDOW[1], WINDOW[2]),
        );
    }
    let entrance_room = openings::entrance_room(&runs[0], &line, EXTERIOR, door, ENTRANCE[0])
        .ok_or_else(|| {
            refuse(
                "lot.street_edge",
                format!(
                    "the street door at [{:.2}, {:.2}] does not fit one wall of edge {street}",
                    door.x, door.y
                ),
            )
        })?;

    // 8. The floorplan.
    let mut plan = Floorplan::new(&spec.id)
        .wall_thicknesses(EXTERIOR, 0.14)
        .slab_thickness(SLAB);
    for slot in SLOTS {
        let key = spec
            .materials
            .get(slot)
            .map_or_else(|| default_material(slot).to_owned(), Clone::clone);
        plan = plan.material(slot, key);
    }
    for (slot, key) in &spec.materials {
        plan = plan.material(slot, key);
    }
    report.doors.push(DoorOutcome {
        id: "entrance".into(),
        storey: 0,
        rooms: [Some(entrance_room), None],
        at: door.to_array(),
    });
    for s in 0..storeys {
        let elevation = s as f64 * h;
        let mut storey = StoreyPlan::new(format!("s{s}"), s as i32, elevation, h - SLAB);
        for room in openings::room_specs(&plans[s].rooms) {
            storey = storey.room(room);
        }
        if s == 0 {
            storey = storey
                .door(DoorSpec::new("entrance", door.to_array()).size(ENTRANCE[0], ENTRANCE[1]));
        }
        for (id, planned) in &doors[s] {
            storey = storey
                .door(DoorSpec::new(id, planned.at.to_array()).size(INNER_DOOR[0], INNER_DOOR[1]));
            report.doors.push(DoorOutcome {
                id: id.clone(),
                storey: s as u32,
                rooms: [
                    Some(planned.rooms[0].clone()),
                    Some(planned.rooms[1].clone()),
                ],
                at: planned.at.to_array(),
            });
        }
        for window in std::mem::take(&mut windows[s]) {
            storey = storey.window(window);
        }
        if let (Some(core), true) = (&core, s >= 1) {
            let [x0, z0, x1, z1] = core.cutout();
            storey = storey.cutout(Cutout::rect(
                format!("well-{s}"),
                [x0, z0],
                [x1 - x0, z1 - z0],
            ));
        }
        plan = plan.storey(storey);
    }
    let mut builder = plan.into_builder().map_err(under_lot)?;

    // 9. Stairs and the guard rail at the top.
    if let Some(core) = &core {
        for s in 0..storeys {
            let elevation = s as f64 * h;
            if s + 1 < storeys {
                let id = format!("{}:stair-{s}", spec.id);
                let part = core
                    .shape
                    .stair(&id, &format!("stair-{s}"))
                    .build()
                    .map_err(under_lot)?;
                builder = builder.part(part).instance(
                    Instance::new(format!("stair-{s}"), &id)
                        .placed(core.pose(elevation))
                        .group(format!("s{s}")),
                );
                let (foot, head) = core.link_points(elevation);
                report.stair_links.push(StairLink {
                    instance: format!("stair-{s}"),
                    lower: format!("stair-{s}"),
                    upper: format!("stair-{}", s + 1),
                    foot,
                    head,
                });
            } else {
                let id = format!("{}:rail-{s}", spec.id);
                let part = core.guard(&id, &format!("stair-{s}")).map_err(under_lot)?;
                builder = builder.part(part).instance(
                    Instance::new(format!("rail-{s}"), &id)
                        .placed(Pose::at([0.0, elevation, 0.0]))
                        .group(format!("s{s}")),
                );
            }
        }
    }

    // 10. Dressing.
    let plinth_id = format!("{}:plinth", spec.id);
    builder = builder
        .part(dress::plinth(&plinth_id, &outer, street, door_face, half).map_err(under_lot)?)
        .instance(Instance::new("plinth", &plinth_id).group("s0"));
    for s in 1..storeys {
        let id = format!("{}:course-{s}", spec.id);
        builder = builder
            .part(dress::string_course(&id, &outer, s as f64 * h).map_err(under_lot)?)
            .instance(Instance::new(format!("course-{s}"), &id).group(format!("s{s}")));
    }

    // 11. The roof.
    let roof_id = format!("{}:roof", spec.id);
    let build_roof = |roof: &RoofSpec| {
        roof.roof(&roof_id, footprint.clone())
            .gable_wall(EXTERIOR)
            .slots("roof", "facade", "trim")
            .build()
    };
    let roof = match build_roof(&spec.roof) {
        Ok(part) => part,
        Err(error) => {
            let pitch = match &spec.roof {
                RoofSpec::Mansard { upper, .. } => *upper,
                RoofSpec::Gable { pitch, .. } => *pitch,
                RoofSpec::Hip { .. } => return Err(under_lot(error)),
            };
            report.roof_fallback = Some(format!("{}: {}", error.path, error.reason));
            build_roof(&RoofSpec::Hip { pitch }).map_err(under_lot)?
        }
    };
    let eave = (storeys - 1) as f64 * h + h - SLAB;
    builder = builder
        .group(MergeGroup::new("roof").storey(storeys as i32))
        .part(roof)
        .instance(
            Instance::new("roof", &roof_id)
                .placed(Pose::at([0.0, eave, 0.0]))
                .group("roof"),
        );

    // 12. Build.
    let building = builder.build().map_err(under_lot)?;
    for (s, plan) in plans.iter().enumerate() {
        let targets = targets(spec, s, plan);
        for (r, room) in plan.rooms.iter().enumerate() {
            let program = &spec.storeys[s].rooms;
            let area = ring_area(&room.ring);
            report.rooms.push(RoomOutcome {
                id: room.id.clone(),
                storey: s as u32,
                area,
                target_area: if room.core { area } else { targets[r] },
                merged_from: if plan.holds[r].len() > 1 {
                    plan.holds[r]
                        .iter()
                        .map(|&q| program[q].id.clone())
                        .collect()
                } else {
                    Vec::new()
                },
            });
        }
    }
    Ok(GeneratedBuilding {
        building,
        frame,
        report,
    })
}

/// Each room's target area: its requests' share of the storey's floor outside the core.
fn targets(spec: &LotSpec, s: usize, plan: &StoreyRooms) -> Vec<f64> {
    let program = &spec.storeys[s].rooms;
    let usable: f64 = plan
        .rooms
        .iter()
        .filter(|r| !r.core)
        .map(|r| ring_area(&r.ring))
        .sum();
    let total: f64 = program.iter().map(|r| r.weight).sum();
    plan.holds
        .iter()
        .map(|held| usable * held.iter().map(|&q| program[q].weight).sum::<f64>() / total)
        .collect()
}

/// Cut one storey into rooms and join them with doors.
#[allow(
    clippy::too_many_arguments,
    reason = "one storey of one lot, and what it needs"
)]
fn plan_storey(
    spec: &LotSpec,
    s: usize,
    program: &StoreyProgram,
    line: &[DVec2],
    grid: &Grid,
    core: Option<&Core>,
    door: DVec2,
    windows: &[DVec2],
    report: &mut LayoutReport,
) -> Result<(StoreyRooms, Vec<(String, openings::PlannedDoor)>), ValidationError> {
    let path = format!("lot.storeys[{s}]");
    let mut grid = grid.clone();
    let mut pieces = match core {
        Some(core) => {
            for (axis, v) in [
                (0, core.rect[0]),
                (0, core.rect[2]),
                (1, core.rect[1]),
                (1, core.rect[3]),
            ] {
                grid.add(axis, v);
            }
            partition::carve(line, core.rect, core.lines_first, &grid).ok_or_else(|| {
                refuse(
                    "lot.core",
                    "the stair core does not lie inside the room line",
                )
            })?
        }
        None => vec![line.to_vec()],
    };
    let door_here = (s == 0).then_some(door);

    // The program, entrance first.
    let mut order: Vec<usize> = (0..program.rooms.len()).collect();
    order.sort_by_key(|&q| !program.rooms[q].entrance);
    let weights: Vec<f64> = program.rooms.iter().map(|r| r.weight).collect();

    // Merge away pieces too small to be rooms, and pieces beyond the program.
    loop {
        let small = |p: &Vec<DVec2>| !partition::roomy(p);
        let too_many = pieces.len() > order.len().min(MAX_PIECES);
        let candidate = pieces
            .iter()
            .enumerate()
            .filter(|(_, p)| too_many || small(p))
            .min_by(|a, b| ring_area(a.1).total_cmp(&ring_area(b.1)))
            .map(|(i, _)| i);
        let Some(i) = candidate.filter(|_| pieces.len() > 1) else {
            break;
        };
        let mut neighbours: Vec<(f64, usize)> = (0..pieces.len())
            .filter(|&j| j != i)
            .map(|j| (partition::shared_length(&pieces[i], &pieces[j]), j))
            .filter(|(l, _)| *l > 1e-6)
            .collect();
        neighbours.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let merged = neighbours
            .iter()
            .find_map(|&(_, j)| partition::union(&pieces[i], &pieces[j], &grid).map(|u| (j, u)));
        let Some((j, union)) = merged else {
            return Err(refuse(
                "lot.footprint",
                format!(
                    "storey {s} leaves a piece of floor too small for a room that joins no other"
                ),
            ));
        };
        pieces[j] = union;
        pieces.remove(i);
    }
    let usable: f64 = pieces.iter().map(|p| ring_area(p)).sum();
    if usable / (order.len() as f64) < 4.0 {
        return Err(refuse(
            "lot.footprint",
            format!(
                "storey {s} has {usable:.1} m² of floor for {} rooms",
                order.len()
            ),
        ));
    }

    // Share the requests among the pieces, the entrance to the piece with the street door.
    let entrance_piece = door_here.and_then(|d| {
        pieces
            .iter()
            .position(|p| partition::on_boundary(p, d, 1e-6))
    });
    let total: f64 = weights.iter().sum();
    let targets: Vec<f64> = weights.iter().map(|w| usable * w / total).collect();
    let areas: Vec<f64> = pieces.iter().map(|p| ring_area(p)).collect();
    let shares = assign(
        &areas,
        &targets,
        &order,
        entrance_piece.map(|p| (p, order[0])),
    );

    let mut ctx = Context {
        line,
        door: door_here,
        grid,
        windows: windows.to_vec(),
        junctions: line
            .iter()
            .chain(pieces.iter().flatten())
            .copied()
            .collect(),
    };
    let mut rooms = Vec::new();
    let mut holds = Vec::new();
    for (piece, requests) in pieces.iter().zip(&shares) {
        for cut in partition::bisect(piece, requests, &weights, &mut ctx) {
            rooms.push(PlanRoom {
                id: format!("s{s}-{}", program.rooms[cut.requests[0]].id),
                ring: cut.ring,
                core: false,
            });
            holds.push(cut.requests);
        }
    }
    if let Some(core) = core {
        rooms.push(PlanRoom {
            id: format!("stair-{s}"),
            ring: rect_ring(core.rect),
            core: true,
        });
        holds.push(Vec::new());
    }

    // Doors on a tree from the street door or the stair; a room the tree misses joins a
    // neighbour and the storey is tried again.
    let root = match (s, core) {
        (0, _) | (_, None) => rooms
            .iter()
            .find(|r| partition::on_boundary(&r.ring, door, 1e-6))
            .map(|r| r.id.clone())
            .ok_or_else(|| refuse(&path, "no room holds the street door"))?,
        (_, Some(_)) => format!("stair-{s}"),
    };
    let strip = core.map_or([0.0; 4], Core::strip);
    loop {
        let room_of = |request: &str| {
            program
                .rooms
                .iter()
                .position(|r| r.id == request)
                .and_then(|q| {
                    holds
                        .iter()
                        .position(|held| held.contains(&q))
                        .map(|r| rooms[r].id.clone())
                })
        };
        let adjacent: Vec<[String; 2]> = spec
            .adjacent
            .iter()
            .filter_map(|[a, b]| match (room_of(a), room_of(b)) {
                (Some(a), Some(b)) if a != b => Some([a, b]),
                _ => None,
            })
            .collect();
        let mut unmet = Vec::new();
        match openings::plan_doors(&rooms, &root, strip, &adjacent, &mut unmet)
            .map_err(under_lot)?
        {
            Doors::Reached(planned) => {
                report.unmet_adjacency.extend(unmet);
                let doors = planned
                    .into_iter()
                    .enumerate()
                    .map(|(k, d)| (format!("d-{s}-{k}"), d))
                    .collect();
                return Ok((StoreyRooms { rooms, holds }, doors));
            }
            Doors::Unreached(unreached) => {
                let shared = openings::shared_runs(&rooms).map_err(under_lot)?;
                let lost = unreached
                    .iter()
                    .find(|id| !rooms.iter().any(|r| r.core && &r.id == *id));
                let Some(lost) = lost else {
                    return Err(refuse(&path, "no door reaches the stair core"));
                };
                let i = rooms
                    .iter()
                    .position(|r| &r.id == lost)
                    .expect("an unreached room is a room");
                let mut neighbours: Vec<(f64, usize)> = rooms
                    .iter()
                    .enumerate()
                    .filter(|(j, r)| *j != i && !r.core)
                    .filter_map(|(j, r)| shared.get(&(lost.clone(), r.id.clone())).map(|l| (*l, j)))
                    .collect();
                neighbours.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
                let merged = neighbours.iter().find_map(|&(_, j)| {
                    partition::union(&rooms[i].ring, &rooms[j].ring, &ctx.grid).map(|u| (j, u))
                });
                let Some((j, union)) = merged else {
                    return Err(refuse(
                        &path,
                        format!("room {lost:?} has no door and no neighbour to join"),
                    ));
                };
                rooms[j].ring = union;
                let moved = std::mem::take(&mut holds[i]);
                holds[j].extend(moved);
                holds[j].sort_by_key(|&q| order.iter().position(|&o| o == q));
                rooms.remove(i);
                holds.remove(i);
            }
        }
    }
}

/// Give every piece at least one request, the entrance to its piece, so that each piece's area
/// is as near its requests' targets as can be: the worst ratio over the pieces, in log terms,
/// is smallest. Requests keep their program order within a piece.
///
/// Every assignment is tried while there are at most [`EXHAUSTIVE`] of them, which covers four
/// pieces and nine rooms. Past that the search would take minutes, so the largest request goes
/// first to the piece with the most floor left, and requests then move and swap between pieces
/// while that makes the worst ratio smaller.
fn assign(
    areas: &[f64],
    targets: &[f64],
    order: &[usize],
    entrance: Option<(usize, usize)>,
) -> Vec<Vec<usize>> {
    let p = areas.len();
    let r = order.len();
    if p == 1 {
        return vec![order.to_vec()];
    }
    let exhaustive = u32::try_from(r)
        .ok()
        .and_then(|r| p.checked_pow(r))
        .filter(|&combos| combos <= EXHAUSTIVE);
    let Some(combos) = exhaustive else {
        let choice = assign_greedily(areas, targets, order, entrance);
        let mut shares = vec![Vec::new(); p];
        for (k, &piece) in choice.iter().enumerate() {
            shares[piece].push(order[k]);
        }
        return shares;
    };
    let mut best: Option<(f64, Vec<usize>)> = None;
    let mut choice = vec![0_usize; r];
    for code in 0..combos {
        let mut c = code;
        for slot in &mut choice {
            *slot = c % p;
            c /= p;
        }
        if let Some((piece, request)) = entrance {
            let k = order
                .iter()
                .position(|&q| q == request)
                .expect("the entrance is requested");
            if choice[k] != piece {
                continue;
            }
        }
        let mut sums = vec![0.0; p];
        for (k, &piece) in choice.iter().enumerate() {
            sums[piece] += targets[order[k]];
        }
        if sums.iter().any(|&t| t <= 0.0) {
            continue;
        }
        let cost = areas
            .iter()
            .zip(&sums)
            .map(|(a, t)| (a / t).ln().abs())
            .fold(0.0, f64::max);
        if best.as_ref().is_none_or(|(b, _)| cost < *b - 1e-12) {
            best = Some((cost, choice.clone()));
        }
    }
    let choice = best.map_or_else(|| vec![0; r], |(_, c)| c);
    let mut shares = vec![Vec::new(); p];
    for (k, &piece) in choice.iter().enumerate() {
        shares[piece].push(order[k]);
    }
    shares
}

/// The piece each request goes to, past [`EXHAUSTIVE`]: largest request first to the piece with
/// the most floor left, then single moves and swaps between pieces while each makes the cost
/// smaller. The cost puts empty pieces first, then the worst log ratio, then the sum of squared
/// log ratios, so a move that helps a piece other than the worst still counts.
fn assign_greedily(
    areas: &[f64],
    targets: &[f64],
    order: &[usize],
    entrance: Option<(usize, usize)>,
) -> Vec<usize> {
    let p = areas.len();
    let r = order.len();
    let pinned = entrance
        .and_then(|(piece, request)| order.iter().position(|&q| q == request).map(|k| (k, piece)));
    let cost = |choice: &[usize]| {
        let mut sums = vec![0.0; p];
        for (k, &piece) in choice.iter().enumerate() {
            sums[piece] += targets[order[k]];
        }
        let empty = sums.iter().filter(|&&t| t <= 0.0).count();
        let logs: Vec<f64> = areas
            .iter()
            .zip(&sums)
            .filter(|(_, t)| **t > 0.0)
            .map(|(a, t)| (a / t).ln().abs())
            .collect();
        (
            empty,
            logs.iter().copied().fold(0.0, f64::max),
            logs.iter().map(|l| l * l).sum::<f64>(),
        )
    };
    let better = |a: (usize, f64, f64), b: (usize, f64, f64)| {
        a.0 < b.0
            || (a.0 == b.0 && (a.1 < b.1 - 1e-12 || (a.1 <= b.1 + 1e-12 && a.2 < b.2 - 1e-12)))
    };

    let mut choice = vec![usize::MAX; r];
    let mut left = areas.to_vec();
    if let Some((k, piece)) = pinned {
        choice[k] = piece;
        left[piece] -= targets[order[k]];
    }
    let mut by_size: Vec<usize> = (0..r).filter(|&k| choice[k] == usize::MAX).collect();
    by_size.sort_by(|&a, &b| {
        targets[order[b]]
            .total_cmp(&targets[order[a]])
            .then(a.cmp(&b))
    });
    for k in by_size {
        let piece = (0..p)
            .max_by(|&a, &b| left[a].total_cmp(&left[b]).then(b.cmp(&a)))
            .expect("at least two pieces");
        choice[k] = piece;
        left[piece] -= targets[order[k]];
    }

    let free = |k: usize| pinned.is_none_or(|(pin, _)| pin != k);
    let mut current = cost(&choice);
    // Each accepted step lowers the cost, so the loop ends; the bound keeps it short.
    for _ in 0..r * r {
        let mut step = None;
        'search: for k in (0..r).filter(|&k| free(k)) {
            for piece in (0..p).filter(|&piece| piece != choice[k]) {
                let mut next = choice.clone();
                next[k] = piece;
                let c = cost(&next);
                if better(c, current) {
                    step = Some((next, c));
                    break 'search;
                }
            }
            for j in (k + 1..r).filter(|&j| free(j) && choice[j] != choice[k]) {
                let mut next = choice.clone();
                next.swap(k, j);
                let c = cost(&next);
                if better(c, current) {
                    step = Some((next, c));
                    break 'search;
                }
            }
        }
        let Some((next, c)) = step else { break };
        choice = next;
        current = c;
    }
    choice
}
