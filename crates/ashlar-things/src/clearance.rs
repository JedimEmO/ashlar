//! Clearances: things that pass into each other, and things that pass into a wall.
//!
//! The dressing steps keep their own things apart as they place them. These checks are for
//! the list as a whole, after a game has overridden, moved or added things by hand: they
//! read each thing as its footprint box, posed in 3D, and say how deep two boxes meet.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "plan points, corners and sizes, named as the drawings name them"
)]

use std::collections::BTreeMap;

use ashlar::furnish::FurnishRoom;
use ashlar::glam::{DVec2, DVec3};

use crate::arrange::footprint_corners;
use crate::dress::Placement;
use crate::family::Kit;
use crate::floor::outside;
use crate::id::ThingId;

/// A footprint box posed in 3D: its middle, its three unit axes and its half sizes.
struct Boxed {
    centre: DVec3,
    axes: [DVec3; 3],
    half: [f64; 3],
}

impl Boxed {
    fn of(placement: &Placement, kit: &Kit) -> Option<Self> {
        let family = kit.get(&placement.family)?;
        let [a, u, d] = family.footprint(&placement.request);
        let pose = placement.pose;
        Some(Self {
            centre: pose.transform_point(DVec3::new(0.0, u * 0.5, d * 0.5)),
            axes: [DVec3::X, DVec3::Y, DVec3::Z].map(|axis| pose.rotation * axis),
            half: [a * 0.5, u * 0.5, d * 0.5],
        })
    }

    /// Half the box's extent along `axis`.
    fn reach(&self, axis: DVec3) -> f64 {
        (0..3)
            .map(|k| self.half[k] * self.axes[k].dot(axis).abs())
            .sum()
    }

    /// How deep two boxes pass into each other: the least overlap over every separating
    /// axis, or `None` when one separates them.
    fn depth(&self, other: &Self) -> Option<f64> {
        let mut axes: Vec<DVec3> = self.axes.iter().chain(&other.axes).copied().collect();
        for a in &self.axes {
            for b in &other.axes {
                if let Some(axis) = a.cross(*b).try_normalize() {
                    axes.push(axis);
                }
            }
        }
        let between = other.centre - self.centre;
        let mut least = f64::INFINITY;
        for axis in axes {
            let overlap = self.reach(axis) + other.reach(axis) - between.dot(axis).abs();
            if overlap <= 0.0 {
                return None;
            }
            least = least.min(overlap);
        }
        Some(least)
    }
}

/// Every pair of placements whose footprint boxes (`Family::footprint` at the placement's
/// request, posed in 3D) pass into each other by more than `tolerance`, metres, as
/// `(a, b, depth)`. A thing and its host or its own contents are not a pair. Separating axes
/// over the two oriented boxes.
///
/// A thing's contents are what names it as `host`, and theirs in turn, to any depth. A pair
/// is given in list order, `a` before `b`. A placement whose family the kit lacks is passed
/// over.
#[must_use]
pub fn overlaps(
    placements: &[Placement],
    kit: &Kit,
    tolerance: f64,
) -> Vec<(ThingId, ThingId, f64)> {
    let boxes: Vec<Option<Boxed>> = placements.iter().map(|p| Boxed::of(p, kit)).collect();
    let host_of: BTreeMap<&str, &str> = placements
        .iter()
        .filter_map(|p| Some((p.id.as_str(), p.host.as_deref()?)))
        .collect();
    let carries = |above: &str, below: &str| {
        let mut at = below;
        for _ in 0..placements.len() {
            match host_of.get(at) {
                Some(host) if *host == above => return true,
                Some(host) => at = host,
                None => return false,
            }
        }
        false
    };
    let mut out = Vec::new();
    for (i, a) in placements.iter().enumerate() {
        let Some(box_a) = &boxes[i] else {
            continue;
        };
        for (j, b) in placements.iter().enumerate().skip(i + 1) {
            let Some(box_b) = &boxes[j] else {
                continue;
            };
            if carries(a.id.as_str(), b.id.as_str()) || carries(b.id.as_str(), a.id.as_str()) {
                continue;
            }
            // A cheap test first: the two boxes' spheres.
            let reach = box_a.half.iter().map(|h| h * h).sum::<f64>().sqrt()
                + box_b.half.iter().map(|h| h * h).sum::<f64>().sqrt();
            if box_a.centre.distance(box_b.centre) > reach + tolerance {
                continue;
            }
            if let Some(depth) = box_a.depth(box_b)
                && depth > tolerance
            {
                out.push((a.id.clone(), b.id.clone(), depth));
            }
        }
    }
    out
}

/// Every placement in a room whose footprint leaves the room's ring, shrunk by nothing, by more
/// than `tolerance`, metres: a thing in a wall.
///
/// The depth is how far the footprint box's farthest corner lies outside the ring in plan.
/// A placement in no room, or in a room `rooms` does not list, is passed over.
#[must_use]
pub fn outside_rooms(
    placements: &[Placement],
    rooms: &[FurnishRoom],
    kit: &Kit,
    tolerance: f64,
) -> Vec<(ThingId, f64)> {
    let mut out = Vec::new();
    for placement in placements {
        let Some(room) = placement
            .room
            .as_deref()
            .and_then(|id| rooms.iter().find(|room| room.id == id))
        else {
            continue;
        };
        let Some(family) = kit.get(&placement.family) else {
            continue;
        };
        let ring: Vec<DVec2> = room.ring.iter().copied().map(DVec2::from_array).collect();
        let corners = footprint_corners(family.footprint(&placement.request), placement.pose);
        let depth = corners
            .iter()
            .map(|c| outside(&ring, DVec2::new(c.x, c.z)))
            .fold(0.0, f64::max);
        if depth > tolerance {
            out.push((placement.id.clone(), depth));
        }
    }
    out
}
