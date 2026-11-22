//! The station's hull: one building of the plates that close each built
//! section over its ceilings and under its slab, with a bezel ring round
//! every viewport outside. It is the chunk's ground, so it has no rooms;
//! the walker stands on the sections' own slabs. The roofs carry the one
//! proxy, since a plan's 2 cm ceiling carries none and a walker on a bunk
//! or a counter would otherwise jump through it.

use anyhow::Result;
use ashlar::{Building, Collision, Element, Geometry, Instance, Part};
use ashlar_showcase::scifi::station::hull::{self, Opening};
pub use ashlar_showcase::scifi::station::hull::{OVERHANG, PLATE, RIB_HEIGHT, RIB_PITCH};

use super::Section;

/// The exterior walls' thickness every section is planned with.
pub const EXTERIOR_WALL: f64 = 0.3;
/// The slab's thickness under every section.
pub const SLAB: f64 = 0.3;
/// The ceiling a plan hangs in each room, which the roof sits on.
pub const CEILING: f64 = 0.02;

/// One room's cover in plan, `[x, z]` from `min` to `max`, over a room of
/// clear height `clear` on a deck at `floor`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    /// The least corner.
    pub min: [f64; 2],
    /// The greatest corner.
    pub max: [f64; 2],
    /// The room's deck.
    pub floor: f64,
    /// The room's clear height.
    pub clear: f64,
}

/// A section's rings' reach along the spine, `[west, east]`.
fn reach(section: &Section) -> [f64; 2] {
    section
        .rooms
        .iter()
        .flat_map(|room| room.ring.iter().map(|[x, _]| *x))
        .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], x| {
            [lo.min(x), hi.max(x)]
        })
}

/// Each room of `section` covered over its walls and an overhang past
/// them, as far as the junction with a built neighbour in `sections` and
/// no farther.
///
/// A room's cover is the bounds of its ring grown by the exterior wall and
/// [`OVERHANG`]. Two sections meet back to back, wall to wall, so where a
/// neighbour stands the cover stops at the line between the two walls:
/// one section's roof running on over the other's would stand in its walls
/// at another height.
#[must_use]
pub fn covers(section: &Section, sections: &[Section]) -> Vec<Cover> {
    let [west, east] = reach(section);
    let junction = 2.0 * EXTERIOR_WALL + 1e-6;
    let mut clip = [f64::NEG_INFINITY, f64::INFINITY];
    for other in sections.iter().filter(|other| other.id != section.id) {
        let [other_west, other_east] = reach(other);
        let gap = west - other_east;
        if (0.0..=junction).contains(&gap) {
            clip[0] = clip[0].max(west - gap * 0.5);
        }
        let gap = other_west - east;
        if (0.0..=junction).contains(&gap) {
            clip[1] = clip[1].min(east + gap * 0.5);
        }
    }
    let grow = EXTERIOR_WALL + OVERHANG;
    section
        .rooms
        .iter()
        .map(|room| {
            let mut min = [f64::INFINITY; 2];
            let mut max = [f64::NEG_INFINITY; 2];
            for [x, z] in &room.ring {
                min = [min[0].min(*x), min[1].min(*z)];
                max = [max[0].max(*x), max[1].max(*z)];
            }
            Cover {
                min: [(min[0] - grow).max(clip[0]), min[1] - grow],
                max: [(max[0] + grow).min(clip[1]), max[1] + grow],
                floor: room.floor,
                clear: room.height,
            }
        })
        .collect()
}

/// A box from `min` to `max`.
fn boxed(min: [f64; 3], max: [f64; 3]) -> Geometry {
    Geometry::cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]])
        .placed(ashlar::Pose::at(min))
}

/// One solid of `solids`, joined if there are more.
fn joined(mut solids: Vec<Geometry>) -> Option<Geometry> {
    match solids.len() {
        0 => None,
        1 => solids.pop(),
        _ => Some(Geometry::union_all(solids)),
    }
}

/// The plates over and under each section of `sections`: a roof from the
/// ceiling's top up [`PLATE`] and a belly from the slab's underside down
/// [`PLATE`] over every room's cover, joined per section, with ribs across
/// both at every [`RIB_PITCH`] of `x`. Every piece is exterior and `far`,
/// so no level opens a section to the void. Each roof carries a box proxy:
/// it is the walker's ceiling. A section's rooms share one deck and one
/// clear height, so the box over its whole roof stands at the ceiling's
/// top and nothing walks above it.
///
/// # Errors
///
/// What the part refuses.
pub fn plates(id: &str, sections: &[Section]) -> Result<Part> {
    let mut part = Part::builder(id);
    for section in sections {
        let covers = covers(section, sections);
        let mut roofs = Vec::new();
        let mut bellies = Vec::new();
        let mut ribs = Vec::new();
        for cover in &covers {
            let roof = cover.floor + cover.clear + CEILING;
            let belly = cover.floor - SLAB;
            let [x0, z0] = cover.min;
            let [x1, z1] = cover.max;
            roofs.push(boxed([x0, roof, z0], [x1, roof + PLATE, z1]));
            bellies.push(boxed([x0, belly - PLATE, z0], [x1, belly, z1]));
            let mut x = (x0 / RIB_PITCH).ceil() * RIB_PITCH;
            while x <= x1 - 0.1 {
                if x - 0.1 >= x0 {
                    ribs.push(boxed(
                        [x - 0.1, roof + PLATE, z0],
                        [x + 0.1, roof + PLATE + RIB_HEIGHT, z1],
                    ));
                    ribs.push(boxed(
                        [x - 0.1, belly - PLATE - RIB_HEIGHT, z0],
                        [x + 0.1, belly - PLATE, z1],
                    ));
                }
                x += RIB_PITCH;
            }
        }
        let name = section.id;
        for (kind, solids, slot) in [
            ("roof", roofs, "hull"),
            ("belly", bellies, "hull"),
            ("ribs", ribs, "rib"),
        ] {
            if let Some(solid) = joined(solids) {
                let element = Element::new(format!("{kind}-{name}"), solid, slot).far();
                part = part.element(if kind == "roof" {
                    element.collision(Collision::Bounds)
                } else {
                    element
                });
            }
        }
    }
    Ok(part.build()?)
}

/// Every viewport of a section, on the outer face of its wall.
///
/// An opening between two rooms of the section, a serving hatch say, is in
/// both rooms' openings facing opposite ways, and it is not on an outer
/// wall, so it gets no ring.
#[must_use]
pub fn openings(section: &Section) -> Vec<Opening> {
    let all: Vec<_> = section
        .rooms
        .iter()
        .flat_map(|room| {
            room.openings
                .iter()
                .filter(|o| !o.door)
                .map(move |o| (room, o))
        })
        .collect();
    all.iter()
        .filter(|(_, o)| {
            !all.iter().any(|(_, p)| {
                (p.at[0] - o.at[0]).hypot(p.at[1] - o.at[1]) < 0.3
                    && p.inward[0] * o.inward[0] + p.inward[1] * o.inward[1] < -0.5
            })
        })
        .map(|(room, o)| Opening {
            at: [
                o.at[0] - o.inward[0] * EXTERIOR_WALL,
                room.floor + f64::midpoint(o.sill, o.head),
                o.at[1] - o.inward[1] * EXTERIOR_WALL,
            ],
            normal: [-o.inward[0], 0.0, -o.inward[1]],
            size: [o.width, o.head - o.sill],
        })
        .collect()
}

/// The hull over `sections`: their plates, and a bezel ring round every
/// viewport on the outside.
///
/// # Errors
///
/// What the hull's parts or building refuse.
pub fn build(sections: &[Section]) -> Result<Building> {
    let openings: Vec<Opening> = sections.iter().flat_map(openings).collect();
    let mut builder = Building::builder(super::HULL)
        .part(plates("station:hull", sections)?)
        .instance(Instance::new("hull", "station:hull"));
    if !openings.is_empty() {
        builder = builder
            .part(hull::hull("station:hull-bezels", &[], &openings)?)
            .instance(Instance::new("bezels", "station:hull-bezels"));
    }
    for (slot, key) in super::palette::bindings() {
        if ["hull", "rib", "bezel"].contains(&slot) {
            builder = builder.material(slot, key);
        }
    }
    Ok(builder.build()?)
}
