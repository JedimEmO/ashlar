//! What the viewports see outside the station: the truss, the solar wings,
//! the radiators, the dish, the docking ring and the docked shuttle.
//!
//! A station's rooms look out through north and east walls only, at a planet
//! below the horizon to the north, so the exterior is laid out for those
//! windows. The main truss crosses the works on a mast and runs north and
//! south, low enough that its far end, its radiators and the north wing
//! stand in the upper half of the cabins' and the hydroponics' viewports.
//! The dish hangs east of the bridge on a dropped boom, in front of its
//! three east viewports. The shuttle lies docked off the collar's west wall,
//! which no viewport sees; it is there for the outside, at a distance.
//!
//! Every piece is a kit part placed where it stands, so each one's level
//! is chosen by its own distance from the eye. The exterior is cooked with
//! its own [`ladder`], whose first level ends at [`NEAR`]: the truss's
//! battens and diagonals are a few centimetres thick, under a pixel past
//! about 30 m, and shimmer under the temporal resolve there, so the far
//! arm and the wings draw at level 1, which keeps the truss's longerons and
//! drops its lattice.

use std::f64::consts::{FRAC_PI_2, PI};

use anyhow::Result;
use ashlar::glam::{DQuat, DVec3};
use ashlar::{Building, Instance, LodPolicy, Part, Pose};
use ashlar_showcase::scifi::station::exterior::{
    self as kit, HINGE, PORT, RADIATOR, SEGMENT, TRUSS, TRUSS_BAY,
};

use super::{bridge, dock, works};

/// Where the mast stands on the works' roof, `[x, z]`: on the corridor's
/// middle, clear of the hull's ribs either side.
pub const MAST: [f64; 2] = [20.4, 0.0];
/// The mast's top.
pub const MAST_TOP: f64 = 12.0;
/// The main truss's centre line over the deck.
pub const TRUSS_Y: f64 = 5.0;
/// How many truss segments each arm has, north and south.
pub const ARM: u32 = 6;
/// The node's size, where the mast crosses the truss.
pub const NODE: f64 = 1.5;
/// How far up from flat the wings are turned on their hinges, radians:
/// enough that their cells face the station and catch the low sun.
pub const WING_TILT: f64 = 0.44;
/// Where a radiator stands out from the truss's centre line, in `X`.
pub const RADIATOR_OUT: f64 = 4.0;
/// Where the radiators start along each arm, from the node.
pub const RADIATOR_FROM: f64 = 13.0;
/// The dish's foot on the bridge's roof, `[x, z]`.
pub const DISH_FOOT: [f64; 2] = [37.0, 2.6];
/// The end of the dish's boom, east of the bridge and under its roof line.
pub const DISH_BOOM_END: [f64; 3] = [43.2, 1.9, 2.6];
/// The way the dish faces: north and down, towards the planet, turned a
/// little west so its face is seen from the bridge.
pub const DISH_AXIS: [f64; 3] = [-0.35, -0.35, 0.87];
/// Where the docking ring stands along the collar.
pub const RING_X: f64 = -15.5;
/// The docking port's centre line over the deck.
pub const PORT_Y: f64 = 1.2;

/// The dock's collar ring as the dock plans it, `[min, max]` in `[x, z]`:
/// the ring the docking ring goes round and whose west wall the port is on.
/// A test holds it to the dock's own room.
pub const COLLAR: [[f64; 2]; 2] = [[-17.0, -1.0], [-14.0, 1.0]];

/// Whether the exterior is built: what [`super::structure_keys`] asks,
/// without building it to find out. [`build`] answers it when it is.
pub const BUILT: bool = true;

/// Where the exterior's level 0 ends, metres from a piece's placement.
pub const NEAR: f32 = 30.0;

/// The ladder the exterior is cooked with: [`LodPolicy::ladder`] with its
/// first level ending at [`NEAR`].
#[must_use]
pub fn ladder() -> Vec<LodPolicy> {
    let mut ladder = LodPolicy::ladder();
    ladder[0].until = Some(NEAR);
    ladder
}

/// The ids of the instances whose outlines every level keeps.
pub const OUTLINES: [&str; 3] = ["wing-north", "wing-south", "shuttle"];

/// The top of the hull's roof over a section of clear height `clear`.
#[must_use]
pub fn roof_top(clear: f64) -> f64 {
    clear + super::hull::CEILING + super::hull::PLATE
}

/// A rotation that takes `+Z` to `to`.
fn facing(to: DVec3) -> DQuat {
    DQuat::from_rotation_arc(DVec3::Z, to.normalize())
}

/// The kit parts the exterior places, each at the size it is placed at.
fn parts() -> Result<Vec<Part>> {
    let mast = MAST_TOP - roof_top(works::CLEAR) - 0.1;
    let boom = boom();
    Ok(vec![
        kit::truss("station:truss", SEGMENT, TRUSS, TRUSS_BAY)?,
        kit::truss("station:mast", mast, 1.0, 1.0)?,
        kit::truss("station:dish-riser", DISH_RISE, 0.4, 0.5)?,
        kit::truss("station:dish-boom", boom.length(), 0.4, 0.7)?,
        kit::node("station:truss-node", NODE)?,
        kit::node("station:dish-node", 0.55)?,
        kit::mast_foot("station:mast-foot", 1.6, 1.0)?,
        kit::mast_foot("station:dish-foot", 0.9, 0.4)?,
        kit::mast_head("station:mast-head", 1.0)?,
        kit::wing_mount("station:wing-mount", TRUSS)?,
        kit::solar_wing("station:solar-wing")?,
        kit::radiator("station:radiator")?,
        kit::dish("station:dish")?,
        kit::docking_ring("station:docking-ring", ring_inside(), RING_DEPTH)?,
        kit::docking_port("station:docking-port")?,
        kit::shuttle("station:shuttle")?,
    ])
}

/// The docking ring's depth along the collar.
const RING_DEPTH: f64 = 0.3;

/// How high the dish's riser stands over its foot.
const DISH_RISE: f64 = 0.9;

/// The dish's boom, from the riser's head to [`DISH_BOOM_END`].
fn boom() -> DVec3 {
    DVec3::from_array(DISH_BOOM_END) - boom_start()
}

/// The riser's head, where the boom starts.
fn boom_start() -> DVec3 {
    let roof = roof_top(bridge::CLEAR);
    DVec3::new(DISH_FOOT[0], roof + 0.1 + DISH_RISE, DISH_FOOT[1])
}

/// The inside of the docking ring, `[across, up]`: the collar's hull
/// plates and a few centimetres round them.
fn ring_inside() -> [f64; 2] {
    let reach = super::hull::EXTERIOR_WALL + super::hull::OVERHANG;
    let across = (COLLAR[1][1] - COLLAR[0][1]) + 2.0 * reach + 0.1;
    let up = roof_top(dock::CLEAR) + super::hull::SLAB + super::hull::PLATE + 0.13;
    [across, up]
}

/// The ring's middle height: halfway between the belly's underside and
/// the roof's top.
fn ring_middle() -> f64 {
    f64::midpoint(
        roof_top(dock::CLEAR),
        -super::hull::SLAB - super::hull::PLATE,
    )
}

/// `part` placed at `pose` as `id`.
fn at(id: &str, part: &str, pose: Pose) -> Instance {
    Instance::new(id, part).placed(pose)
}

/// A turn that stands a part's `+Z` up `+Y`.
fn up() -> DQuat {
    DQuat::from_rotation_x(-FRAC_PI_2)
}

/// Every placement of the exterior.
fn instances() -> Vec<Instance> {
    let mut out = truss();
    out.extend(radiators());
    out.extend(dish_instances());
    out.extend(docked());
    out
}

/// The mast, the node, both arms of the truss and the wings at their ends.
fn truss() -> Vec<Instance> {
    let [mx, mz] = MAST;
    let roof = roof_top(works::CLEAR);
    let up = up();
    let south = DQuat::from_rotation_y(PI);
    let mut out = vec![
        at("mast-foot", "station:mast-foot", Pose::at([mx, roof, mz])),
        at(
            "mast",
            "station:mast",
            Pose::at([mx, roof + 0.1, mz]).rotated(up),
        ),
        at(
            "mast-head",
            "station:mast-head",
            Pose::at([mx, MAST_TOP, mz]),
        ),
        at("node", "station:truss-node", Pose::at([mx, TRUSS_Y, mz])),
    ];
    let start = NODE * 0.5;
    let end = start + SEGMENT * f64::from(ARM);
    for (side, turn, name) in [(1.0, DQuat::IDENTITY, "north"), (-1.0, south, "south")] {
        for k in 0..ARM {
            let z = mz + side * (start + SEGMENT * f64::from(k));
            out.push(at(
                &format!("truss-{name}-{k}"),
                "station:truss",
                Pose::at([mx, TRUSS_Y, z]).rotated(turn),
            ));
        }
        let tip = mz + side * end;
        out.push(at(
            &format!("mount-{name}"),
            "station:wing-mount",
            Pose::at([mx, TRUSS_Y, tip]).rotated(turn),
        ));
        out.push(at(
            &format!("wing-{name}"),
            "station:solar-wing",
            Pose::at([mx, TRUSS_Y, tip + side * HINGE])
                .rotated(turn * DQuat::from_rotation_x(-WING_TILT)),
        ));
    }
    out
}

/// The four radiators.
fn radiators() -> Vec<Instance> {
    let [mx, mz] = MAST;
    let south = DQuat::from_rotation_y(PI);
    // The radiators hang from arms under the truss's bottom chord: each
    // runs along the truss from its start and reaches back to it.
    let hang = TRUSS_Y - TRUSS * 0.5 + 0.1;
    let length = RADIATOR[0];
    [
        (
            "radiator-nw",
            mx - RADIATOR_OUT,
            RADIATOR_FROM,
            DQuat::IDENTITY,
        ),
        (
            "radiator-ne",
            mx + RADIATOR_OUT,
            RADIATOR_FROM + length,
            south,
        ),
        (
            "radiator-sw",
            mx - RADIATOR_OUT,
            -RADIATOR_FROM - length,
            DQuat::IDENTITY,
        ),
        ("radiator-se", mx + RADIATOR_OUT, -RADIATOR_FROM, south),
    ]
    .map(|(name, x, z, turn)| {
        at(
            name,
            "station:radiator",
            Pose::at([x, hang, mz + z]).rotated(turn),
        )
    })
    .into()
}

/// The dish on its foot, riser and boom off the bridge's roof.
fn dish_instances() -> Vec<Instance> {
    let up = up();
    let roof = roof_top(bridge::CLEAR);
    let start = boom_start();
    let boom = boom();
    let axis = DVec3::from_array(DISH_AXIS).normalize();
    let end = DVec3::from_array(DISH_BOOM_END);
    vec![
        at(
            "dish-foot",
            "station:dish-foot",
            Pose::at([DISH_FOOT[0], roof, DISH_FOOT[1]]),
        ),
        at(
            "dish-riser",
            "station:dish-riser",
            Pose::at([DISH_FOOT[0], roof + 0.1, DISH_FOOT[1]]).rotated(up),
        ),
        at("dish-node", "station:dish-node", Pose::at(start.to_array())),
        at(
            "dish-node-end",
            "station:dish-node",
            Pose::at(end.to_array()),
        ),
        at(
            "dish-boom",
            "station:dish-boom",
            Pose::at(start.to_array()).rotated(facing(boom)),
        ),
        at(
            "dish",
            "station:dish",
            Pose::at((end + axis * 0.5).to_array())
                .rotated(DQuat::from_rotation_arc(DVec3::Y, axis)),
        ),
    ]
}

/// The docking ring round the collar, the port on its west wall and the
/// shuttle docked to the port.
fn docked() -> Vec<Instance> {
    let wall = COLLAR[0][0] - super::hull::EXTERIOR_WALL;
    vec![
        at(
            "docking-ring",
            "station:docking-ring",
            Pose::at([
                RING_X - RING_DEPTH * 0.5,
                ring_middle(),
                f64::midpoint(COLLAR[0][1], COLLAR[1][1]),
            ]),
        ),
        at(
            "docking-port",
            "station:docking-port",
            Pose::at([wall, PORT_Y, 0.0]),
        ),
        at(
            "shuttle",
            "station:shuttle",
            Pose::at([wall - PORT[1], PORT_Y, 0.0]),
        ),
    ]
}

/// The exterior, placed at the identity in the chunk.
///
/// # Errors
///
/// A kit part or the building that refuses.
pub fn build() -> Result<Option<Building>> {
    if !BUILT {
        return Ok(None);
    }
    let mut builder = Building::builder(super::EXTERIOR);
    for part in parts()? {
        builder = builder.part(part);
    }
    for instance in instances() {
        builder = builder.instance(instance);
    }
    for (slot, key) in bindings() {
        builder = builder.material(slot, key);
    }
    Ok(Some(builder.build()?))
}

/// Every slot the exterior binds and its key: the kit's palette and the
/// exterior's own.
#[must_use]
pub fn bindings() -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<_> = ashlar_showcase::scifi::station::PALETTE.to_vec();
    out.extend(kit::SLOTS);
    out
}
