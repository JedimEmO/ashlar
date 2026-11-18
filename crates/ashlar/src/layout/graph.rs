//! The room graph of a meshed building: which rooms its doors and stairs join, read from the
//! portals the mesher found and the rooms the building declares, not from what a solver meant.

use std::collections::{BTreeSet, VecDeque};

use glam::DVec3;

use super::StairLink;
use crate::{Building, Portal};

/// How far a door's lowest corner may stand above the floor of a room it opens on.
const SILL: f64 = 0.06;
/// How far either way along a door's normal its two sides are looked for.
const REACH: f64 = 0.40;

/// One end of a link: a room, or outside.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoomEnd {
    /// Outside the building.
    Exterior,
    /// The room with this id.
    Room(String),
}

/// What joins two ends.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkKind {
    /// A door, by its portal id.
    Door(String),
    /// A stair, by its instance id.
    Stair(String),
}

/// Two ends and what joins them.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomLink {
    /// One end.
    pub a: RoomEnd,
    /// The other.
    pub b: RoomEnd,
    /// The door or stair between them.
    pub via: LinkKind,
}

/// Every room of a building and the links between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomGraph {
    /// Every declared room's id.
    pub rooms: BTreeSet<String>,
    /// Every door and stair, in the order found.
    pub links: Vec<RoomLink>,
}

impl RoomGraph {
    /// Rooms reachable from [`RoomEnd::Exterior`] through doors and stairs.
    pub fn reachable_from_exterior(&self) -> BTreeSet<String> {
        let mut seen: BTreeSet<RoomEnd> = BTreeSet::from([RoomEnd::Exterior]);
        let mut queue = VecDeque::from([RoomEnd::Exterior]);
        while let Some(here) = queue.pop_front() {
            for link in &self.links {
                let next = if link.a == here {
                    &link.b
                } else if link.b == here {
                    &link.a
                } else {
                    continue;
                };
                if seen.insert(next.clone()) {
                    queue.push_back(next.clone());
                }
            }
        }
        seen.into_iter()
            .filter_map(|end| match end {
                RoomEnd::Room(id) => Some(id),
                RoomEnd::Exterior => None,
            })
            .collect()
    }
}

/// The building's room graph from what was meshed.
///
/// A portal is a door when its lowest corner is within 6 cm of the floor of a room on either
/// side of it; others, windows, are left out. Its sides are the points 0.4 m either way along
/// its normal from its centre, each in the first room that contains it, or outside. A stair
/// joins the room holding its foot to the room holding its head, which must be one storey up.
///
/// # Errors
///
/// A door whose two sides are one room or both outside, and a stair whose foot or head is in no
/// room or whose rooms are not one storey apart. The message names the portal or stair and the
/// point.
pub fn room_graph(
    building: &Building,
    portals: &[Portal],
    stairs: &[StairLink],
) -> Result<RoomGraph, String> {
    let mut graph = RoomGraph {
        rooms: building.rooms().iter().map(|r| r.id.clone()).collect(),
        links: Vec::new(),
    };
    let end = |p: DVec3| match building.room_at(p) {
        Some(room) => RoomEnd::Room(room.id.clone()),
        None => RoomEnd::Exterior,
    };
    for portal in portals {
        let centre = portal.corners.iter().copied().sum::<DVec3>() / 4.0;
        let lowest = portal
            .corners
            .iter()
            .map(|c| c.y)
            .fold(f64::INFINITY, f64::min);
        let sides = [
            centre + portal.normal * REACH,
            centre - portal.normal * REACH,
        ];
        let ends = sides.map(end);
        let on_floor = ends.iter().any(|e| match e {
            RoomEnd::Room(id) => building
                .rooms()
                .iter()
                .find(|r| &r.id == id)
                .is_some_and(|r| (lowest - r.pose.translation.y).abs() <= SILL),
            RoomEnd::Exterior => false,
        });
        if !on_floor {
            continue;
        }
        let [a, b] = ends;
        if a == b {
            return Err(format!(
                "door {} at {centre} opens on {} on both sides",
                portal.id,
                match &a {
                    RoomEnd::Room(id) => format!("room {id:?}"),
                    RoomEnd::Exterior => "the exterior".into(),
                }
            ));
        }
        graph.links.push(RoomLink {
            a,
            b,
            via: LinkKind::Door(portal.id.clone()),
        });
    }
    for stair in stairs {
        let room = |p: DVec3, which: &str| {
            building.room_at(p).map(|r| r.id.clone()).ok_or_else(|| {
                format!(
                    "the {which} of stair {} at {p} is in no room",
                    stair.instance
                )
            })
        };
        let (foot, head) = (room(stair.foot, "foot")?, room(stair.head, "head")?);
        let (lower, upper) = (building.room_storey(&foot), building.room_storey(&head));
        if !matches!((lower, upper), (Some(l), Some(u)) if u == l + 1) {
            return Err(format!(
                "stair {} joins room {foot:?} (storey {lower:?}) at {} to room {head:?} (storey \
                 {upper:?}) at {}, which is not one storey up",
                stair.instance, stair.foot, stair.head
            ));
        }
        graph.links.push(RoomLink {
            a: RoomEnd::Room(foot),
            b: RoomEnd::Room(head),
            via: LinkKind::Stair(stair.instance.clone()),
        });
    }
    Ok(graph)
}
