//! Doors and windows: a door on every edge of a spanning tree of the rooms, grown breadth first
//! from the street door or the stair, and a window at every bay of the facade that fits a wall.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use glam::DVec2;

use super::partition::segment_distance;
use crate::ValidationError;
use crate::floorplan::{RoomSpec, WallRun, wall_runs};
use crate::footprint::line_intersection;

/// A door's clear width between rooms, unless the lot says otherwise.
pub(super) const DOOR_WIDTH: f64 = 0.9;
/// A window's clear width, unless the lot says otherwise.
pub(super) const WINDOW_WIDTH: f64 = 1.2;
/// The reveal collar either side of an opening.
const COLLAR: f64 = 0.04;
/// Wall kept beyond a door's collar at each end of its run. A partition meeting the run's end
/// takes 7 cm of it and the baseboard along that partition another 2; the door's casing
/// reaches about 7.5 cm past the opening, so 0.10 m left the casing in the baseboard.
const DOOR_SPARE: f64 = 0.16;
/// Wall kept beyond a window's collar at each end of its run.
const WINDOW_SPARE: f64 = 0.10;

/// Shortest shared run that takes a door `width` wide.
pub(super) fn door_run(width: f64) -> f64 {
    width + 2.0 * (COLLAR + DOOR_SPARE)
}

/// One planned room of a storey.
#[derive(Clone, Debug)]
pub(super) struct PlanRoom {
    pub(super) id: String,
    pub(super) ring: Vec<DVec2>,
    pub(super) core: bool,
}

pub(super) fn room_specs(rooms: &[PlanRoom]) -> Vec<RoomSpec> {
    rooms
        .iter()
        .map(|r| {
            RoomSpec::polygon(
                &r.id,
                r.ring.iter().map(DVec2::to_array),
                "plaster",
                "floor",
                "ceiling",
            )
        })
        .collect()
}

/// A door the tree or an adjacency asked for.
#[derive(Clone, Debug)]
pub(super) struct PlannedDoor {
    pub(super) rooms: [String; 2],
    pub(super) at: DVec2,
}

/// Where a door between two rooms can go: the run's middle, or for the core the middle of the
/// part of the run beside its landing strip, with the usable length.
fn door_spot(run: &WallRun, strip: Option<[f64; 4]>, width: f64) -> Option<(f64, DVec2)> {
    let (a, b) = (DVec2::from_array(run.a), DVec2::from_array(run.b));
    let (a, b) = match strip {
        None => (a, b),
        Some([x0, z0, x1, z1]) => {
            // Clip the run to the strip's box, grown by a hair.
            let d = b - a;
            let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
            for (axis, min, max) in [(0, x0, x1), (1, z0, z1)] {
                let (p, q) = (a[axis], d[axis]);
                if q.abs() < 1e-12 {
                    if p < min - 1e-6 || p > max + 1e-6 {
                        return None;
                    }
                } else {
                    let (t0, t1) = ((min - 1e-6 - p) / q, (max + 1e-6 - p) / q);
                    lo = lo.max(t0.min(t1));
                    hi = hi.min(t0.max(t1));
                }
            }
            if hi <= lo {
                return None;
            }
            (a + d * lo, a + d * hi)
        }
    };
    let length = a.distance(b);
    (length >= door_run(width) - 1e-9).then(|| (length, a.midpoint(b)))
}

/// The tree's doors, or the rooms the tree cannot reach.
pub(super) enum Doors {
    Reached(Vec<PlannedDoor>),
    Unreached(Vec<String>),
}

/// Doors for one storey, each `width` wide: a breadth-first tree from `root`, then one per
/// requested adjacency that has a usable run.
pub(super) fn plan_doors(
    rooms: &[PlanRoom],
    root: &str,
    strip: [f64; 4],
    width: f64,
    adjacent: &[[String; 2]],
    unmet: &mut Vec<[String; 2]>,
) -> Result<Doors, ValidationError> {
    let runs = wall_runs(&room_specs(rooms))?;
    let core: BTreeSet<&str> = rooms
        .iter()
        .filter(|r| r.core)
        .map(|r| r.id.as_str())
        .collect();
    // The best spot for each pair of rooms: the longest usable stretch.
    let mut spots: BTreeMap<(String, String), (f64, DVec2)> = BTreeMap::new();
    for run in &runs {
        let Some(back) = &run.back else { continue };
        let pair = if run.front < *back {
            (run.front.clone(), back.clone())
        } else {
            (back.clone(), run.front.clone())
        };
        let into_core = core.contains(run.front.as_str()) || core.contains(back.as_str());
        if let Some(spot) = door_spot(run, into_core.then_some(strip), width)
            && spots.get(&pair).is_none_or(|(l, _)| spot.0 > *l + 1e-9)
        {
            spots.insert(pair, spot);
        }
    }
    let neighbours = |id: &str| -> Vec<(f64, String)> {
        let mut out: Vec<(f64, String)> = spots
            .iter()
            .filter_map(|((a, b), (l, _))| {
                if a == id {
                    Some((*l, b.clone()))
                } else if b == id {
                    Some((*l, a.clone()))
                } else {
                    None
                }
            })
            .collect();
        out.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
        out
    };
    let mut reached = BTreeSet::from([root.to_owned()]);
    let mut queue = VecDeque::from([root.to_owned()]);
    let mut doors = Vec::new();
    while let Some(here) = queue.pop_front() {
        for (_, next) in neighbours(&here) {
            if reached.insert(next.clone()) {
                let pair = if here < next {
                    (here.clone(), next.clone())
                } else {
                    (next.clone(), here.clone())
                };
                doors.push(PlannedDoor {
                    rooms: [here.clone(), next.clone()],
                    at: spots[&pair].1,
                });
                queue.push_back(next);
            }
        }
    }
    let unreached: Vec<String> = rooms
        .iter()
        .filter(|r| !reached.contains(&r.id))
        .map(|r| r.id.clone())
        .collect();
    if !unreached.is_empty() {
        return Ok(Doors::Unreached(unreached));
    }
    for [a, b] in adjacent {
        let pair = if a < b {
            (a.clone(), b.clone())
        } else {
            (b.clone(), a.clone())
        };
        let joined = doors.iter().any(|d| {
            (d.rooms[0] == pair.0 && d.rooms[1] == pair.1)
                || (d.rooms[0] == pair.1 && d.rooms[1] == pair.0)
        });
        if joined {
            continue;
        }
        match spots.get(&pair) {
            Some((_, at)) => doors.push(PlannedDoor {
                rooms: [a.clone(), b.clone()],
                at: *at,
            }),
            None => unmet.push([a.clone(), b.clone()]),
        }
    }
    Ok(Doors::Reached(doors))
}

/// Total length of boundary two rooms share, by their runs.
pub(super) fn shared_runs(
    rooms: &[PlanRoom],
) -> Result<BTreeMap<(String, String), f64>, ValidationError> {
    let mut shared = BTreeMap::new();
    for run in wall_runs(&room_specs(rooms))? {
        if let Some(back) = run.back {
            let length = DVec2::from_array(run.a).distance(DVec2::from_array(run.b));
            for pair in [(run.front.clone(), back.clone()), (back, run.front)] {
                *shared.entry(pair).or_insert(0.0) += length;
            }
        }
    }
    Ok(shared)
}

/// An exterior run's stretch an opening may use, `[from, to]` along it from `a`: the whole run,
/// less what a reflex corner's neighbouring wall covers on the far face.
fn exterior_range(run: &WallRun, line: &[DVec2], thickness: f64) -> (DVec2, DVec2, [f64; 2]) {
    let (a, b) = (DVec2::from_array(run.a), DVec2::from_array(run.b));
    let length = a.distance(b);
    let d = (b - a) / length;
    let n = line.len();
    let left = |v: DVec2| DVec2::new(-v.y, v.x);
    let mut range = [0.0, length];
    for (k, &v) in line.iter().enumerate() {
        let (prev, next) = (line[(k + n - 1) % n], line[(k + 1) % n]);
        let (d0, d1) = ((v - prev).normalize(), (next - v).normalize());
        if d0.perp_dot(d1).abs() < 1e-9 {
            continue;
        }
        let outer0 = v - left(d0) * thickness;
        let outer1 = v - left(d1) * thickness;
        let Some(mitre) = line_intersection(outer0, d0, outer1, d1) else {
            continue;
        };
        if v.distance(a) < 1e-6 && d.dot(d1) > 1.0 - 1e-9 {
            range[0] = range[0].max((mitre - a).dot(d));
        }
        if v.distance(b) < 1e-6 && d.dot(d0) > 1.0 - 1e-9 {
            range[1] = range[1].min((mitre - a).dot(d));
        }
    }
    (a, d, range)
}

/// The room of the one exterior run an opening centred at `at` fits on, with `reach` along
/// the run to either side of its centre (half its width, its collar and the wall to spare).
fn opening_room(
    runs: &[WallRun],
    line: &[DVec2],
    thickness: f64,
    at: DVec2,
    reach: f64,
) -> Option<String> {
    runs.iter()
        .filter(|run| run.back.is_none())
        .find_map(|run| {
            let (a, d, [lo, hi]) = exterior_range(run, line, thickness);
            let b = DVec2::from_array(run.b);
            if segment_distance(at, a, b) > 1e-6 {
                return None;
            }
            let t = (at - a).dot(d);
            (t - reach >= lo - 1e-9 && t + reach <= hi + 1e-9).then(|| run.front.clone())
        })
}

/// The room a window `width` wide centred at `at` opens from, when it fits one exterior run
/// with wall to spare at both ends.
pub(super) fn window_room(
    runs: &[WallRun],
    line: &[DVec2],
    thickness: f64,
    at: DVec2,
    width: f64,
) -> Option<String> {
    opening_room(
        runs,
        line,
        thickness,
        at,
        width * 0.5 + COLLAR + WINDOW_SPARE,
    )
}

/// The room the street door centred at `at`, `width` wide, opens into, when it fits one
/// exterior run.
pub(super) fn entrance_room(
    runs: &[WallRun],
    line: &[DVec2],
    thickness: f64,
    at: DVec2,
    width: f64,
) -> Option<String> {
    opening_room(runs, line, thickness, at, width * 0.5 + COLLAR + DOOR_SPARE)
}
