//! The station's hull: one building of the plates that close each built
//! section over its ceilings and under its slab, with a bezel ring round
//! every viewport outside. It is the chunk's ground, so it has no rooms and
//! no colliders; the walker stands on the sections' own slabs.

use anyhow::Result;
use ashlar::{Building, Instance};
use ashlar_showcase::scifi::station::hull::{self, Opening, Plate};

use super::Section;

/// The exterior walls' thickness every section is planned with.
pub const EXTERIOR_WALL: f64 = 0.3;
/// The slab's thickness under every section.
pub const SLAB: f64 = 0.3;

/// A section's plate: the bounds of its rooms' rings grown by the exterior
/// wall, at the clear height of its tallest room.
fn plate(section: &Section) -> Plate {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    let mut clear: f64 = 0.0;
    for room in &section.rooms {
        clear = clear.max(room.height);
        for [x, z] in &room.ring {
            min = [min[0].min(*x), min[1].min(*z)];
            max = [max[0].max(*x), max[1].max(*z)];
        }
    }
    Plate {
        min: [min[0] - EXTERIOR_WALL, min[1] - EXTERIOR_WALL],
        max: [max[0] + EXTERIOR_WALL, max[1] + EXTERIOR_WALL],
        clear,
        slab: SLAB,
    }
}

/// Every viewport of a section, on the outer face of its wall.
fn openings(section: &Section) -> Vec<Opening> {
    section
        .rooms
        .iter()
        .flat_map(|room| {
            room.openings
                .iter()
                .filter(|o| !o.door)
                .map(move |o| (room, o))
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

/// The hull over `sections`.
///
/// # Errors
///
/// What the hull's part or building refuses.
pub fn build(sections: &[Section]) -> Result<Building> {
    let plates: Vec<Plate> = sections.iter().map(plate).collect();
    let openings: Vec<Opening> = sections.iter().flat_map(openings).collect();
    let part = hull::hull("station:hull", &plates, &openings)?;
    let mut builder = Building::builder(super::HULL)
        .part(part)
        .instance(Instance::new("hull", "station:hull"));
    for (slot, key) in super::palette::bindings() {
        if ["hull", "rib", "bezel"].contains(&slot) {
            builder = builder.material(slot, key);
        }
    }
    Ok(builder.build()?)
}
