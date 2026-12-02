//! What the station has outside its hull: the truss, the solar wings, the
//! radiators, the dish, the docked shuttle, the tanks, the whips and the
//! running lights, and the skin of every section, [`super::skin`].
//!
//! A station's rooms look out through north and east walls only, at a planet
//! below the horizon to the north, so the exterior is laid out for those
//! windows. The main truss crosses the works on a saddle over its tube and
//! runs north and south, its radiators and its wings out past the tubes.
//! The dish hangs east of the bridge on a dropped boom, in front of the
//! bridge's nose. The shuttle lies docked off the collar's west end, which
//! no viewport sees; it is there for the outside, at a distance.
//!
//! What stands on a tube stands at the height the tube is, [`Layout`], so
//! a section made wider or taller carries its equipment up with it.
//!
//! Every piece is a kit part placed where it stands, so each one's level
//! is chosen by its own distance from the eye. The exterior is cooked with
//! its own [`ladder`], whose first level ends at [`NEAR`].

use std::f64::consts::{FRAC_PI_2, PI};

use anyhow::{Context, Result};
use ashlar::glam::{DQuat, DVec3};
use ashlar::{Building, Geometry, Instance, LodPolicy, Part, Pose};
use ashlar_showcase::scifi::station::exterior::{
    self as kit, HINGE, PORT, RADIATOR, SEGMENT, TRUSS, TRUSS_BAY,
};

use super::skin::{self, Shell};
use super::{Section, works};

/// Where the mast stands on the works' tube, `[x, z]`: over the corridor's
/// middle, between two of the tube's ring frames.
pub const MAST: [f64; 2] = [20.4, 0.0];
/// How far the saddle's flat top stands over the works' tube's top.
pub const SADDLE_RISE: f64 = 0.3;
/// How far the mast stands over the truss's centre line.
pub const MAST_OVER: f64 = 6.6;
/// How many truss segments each arm has, north and south.
pub const ARM: u32 = 3;
/// The node's size, where the mast crosses the truss.
pub const NODE: f64 = 1.5;
/// How far up from flat the wings are turned on their hinges, radians:
/// enough that their cells face the station and catch the low sun.
pub const WING_TILT: f64 = 0.44;
/// Where a radiator stands out from the truss's centre line, in `X`.
pub const RADIATOR_OUT: f64 = 4.0;
/// Where the radiators start along each arm, from the node.
pub const RADIATOR_FROM: f64 = 13.0;
/// The dish's foot on the bridge's tube, `[x, z]`.
pub const DISH_FOOT: [f64; 2] = [37.0, 3.0];
/// The end of the dish's boom, east of the bridge and under its roof line.
pub const DISH_BOOM_END: [f64; 3] = [43.2, 1.9, 2.6];
/// The way the dish faces: north and down, towards the planet, turned a
/// little west so its face is seen from the bridge.
pub const DISH_AXIS: [f64; 3] = [-0.35, -0.35, 0.87];
/// The docking port's centre line over the deck.
pub const PORT_Y: f64 = 1.2;

/// The dock's collar ring as the dock plans it, `[min, max]` in `[x, z]`:
/// the room whose west wall the port is on. A test holds it to the dock's
/// own room.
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

/// Where what stands on the station's tubes stands: the heights the tubes
/// give it, from the sections as built.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// Every tube, west to east.
    pub shells: Vec<Shell>,
    /// The works' tube under the mast.
    pub works: Shell,
    /// The saddle's flat top, where the mast's foot stands and the truss's
    /// bottom chord rests.
    pub saddle: f64,
    /// The truss's centre line.
    pub truss_y: f64,
    /// The mast's top.
    pub mast_top: f64,
}

impl Layout {
    /// The layout over `sections`.
    ///
    /// # Errors
    ///
    /// A section with no rooms, or no works under the mast.
    pub fn of(sections: &[Section]) -> Result<Self> {
        let shells = skin::station_shells(sections)?;
        let [mx, mz] = MAST;
        let works = shells
            .iter()
            .find(|s| s.section == works::ID && s.x[0] <= mx && mx <= s.x[1])
            .context("the works' tube is under the mast")?
            .clone();
        let saddle = works.top(mz).context("the mast stands on the works")? + SADDLE_RISE;
        let truss_y = saddle + TRUSS * 0.5;
        Ok(Self {
            shells,
            works,
            saddle,
            truss_y,
            mast_top: truss_y + MAST_OVER,
        })
    }

    /// The top of the tubes over `[x, z]`.
    ///
    /// # Panics
    ///
    /// No tube is there; every caller stands a thing on one.
    #[must_use]
    pub fn top(&self, [x, z]: [f64; 2]) -> f64 {
        skin::top_at(&self.shells, x, z).expect("a tube under it")
    }

    /// The tube a span of the section `id` begins with, the west end of the
    /// station's for the dock and the east end's for the bridge.
    fn end(&self, east: bool) -> &Shell {
        if east {
            self.shells.last().expect("a tube")
        } else {
            self.shells.first().expect("a tube")
        }
    }
}

/// A rotation that takes `+Z` to `to`.
fn facing(to: DVec3) -> DQuat {
    DQuat::from_rotation_arc(DVec3::Z, to.normalize())
}

/// The kit parts the exterior places, each at the size it is placed at.
fn parts(layout: &Layout) -> Result<Vec<Part>> {
    let mast = layout.mast_top - layout.saddle - 0.1;
    let boom = boom(layout);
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
        kit::docking_port("station:docking-port")?,
        kit::shuttle("station:shuttle")?,
        kit::tanks("station:tanks", TANK[0], TANK[1], &tank_spots())?,
        kit::whips("station:whips", 3.0, &whip_spots())?,
        kit::flood("station:flood")?,
        kit::running_lights(
            "station:running-white",
            "beacon-white",
            &running(layout, "white"),
        )?,
        kit::running_lights("station:running-red", "lamp-red", &running(layout, "red"))?,
        kit::running_lights(
            "station:running-green",
            "lamp-green",
            &running(layout, "green"),
        )?,
        saddles(layout)?,
    ])
}

/// The saddles under the truss where it crosses the works' tube: a plate
/// under each side of the truss whose foot follows the tube and whose top
/// is flat at [`Layout::saddle`], placed over the mast.
fn saddles(layout: &Layout) -> Result<Part> {
    let [mx, mz] = MAST;
    let reach = layout.works.radii[0] * 0.45;
    let side = TRUSS * 0.5 - 0.1;
    let plates = Geometry::union_all(
        [mx - side, mx + side].map(|x| skin::saddle(&layout.works, x, 0.3, reach, layout.saddle)),
    )
    .placed(Pose::at([-mx, -layout.saddle, -mz]));
    Ok(Part::builder("station:saddles")
        .element(ashlar::Element::new("plates", plates, "rib").far())
        .build()?)
}

/// How high the dish's riser stands over its foot.
const DISH_RISE: f64 = 1.4;

/// The dish's boom, from the riser's head to [`DISH_BOOM_END`].
fn boom(layout: &Layout) -> DVec3 {
    DVec3::from_array(DISH_BOOM_END) - boom_start(layout)
}

/// The riser's head, where the boom starts.
fn boom_start(layout: &Layout) -> DVec3 {
    let foot = layout.top(DISH_FOOT);
    DVec3::new(DISH_FOOT[0], foot + 0.1 + DISH_RISE, DISH_FOOT[1])
}

/// `part` placed at `pose` as `id`.
fn at(id: &str, part: &str, pose: Pose) -> Instance {
    Instance::new(id, part).placed(pose)
}

/// A turn that stands a part's `+Z` up `+Y`.
fn up() -> DQuat {
    DQuat::from_rotation_x(-FRAC_PI_2)
}

/// The tanks' radius and length.
pub const TANK: [f64; 2] = [0.7, 4.2];
/// Where each tank's west end stands on the hab's tube, `[x, z]`: side by
/// side along the top, between the handrails.
pub const TANKS: [[f64; 2]; 2] = [[2.6, 0.0], [2.6, -2.0]];
/// Where the whips stand on the bridge's tube, `[x, z]`.
pub const WHIPS: [[f64; 2]; 2] = [[36.4, 3.6], [36.4, -3.6]];

/// Every placement of the exterior.
fn instances(layout: &Layout) -> Vec<Instance> {
    let mut out = truss(layout);
    out.extend(radiators(layout));
    out.extend(dish_instances(layout));
    out.extend(docked());
    out.extend(roof_things(layout));
    out
}

/// Each tank's west end on the hab's roof, `[x, z]` from the tanks' middle.
fn tank_spots() -> Vec<[f64; 2]> {
    let [cx, cz] = middle_of(&TANKS);
    TANKS.iter().map(|[x, z]| [x - cx, z - cz]).collect()
}

/// Each whip on the bridge's roof, `[x, z]` from the whips' middle.
fn whip_spots() -> Vec<[f64; 2]> {
    let [cx, cz] = middle_of(&WHIPS);
    WHIPS.iter().map(|[x, z]| [x - cx, z - cz]).collect()
}

/// The middle of `spots`.
fn middle_of(spots: &[[f64; 2]]) -> [f64; 2] {
    #[allow(clippy::cast_precision_loss, reason = "two or three spots")]
    let n = spots.len().max(1) as f64;
    let [x, z] = spots
        .iter()
        .fold([0.0, 0.0], |[x, z], [a, b]| [x + a, z + b]);
    [x / n, z / n]
}

/// Where the running lights of `colour` stand, world `[x, y, z]`: white on
/// the bridge's tube by its nose and at the wings' outer corners, red to the
/// south and green to the north on the dock's collar.
fn running(layout: &Layout, colour: &str) -> Vec<[f64; 3]> {
    match colour {
        "white" => {
            let nose = layout.end(true);
            let x = nose.x[1] - 0.4;
            let mut out: Vec<[f64; 3]> = [-1.0, 1.0]
                .map(|side| {
                    let z = nose.centre[1] + side * nose.radii[0] * 0.45;
                    [x, layout.top([x, z]) - 0.03, z]
                })
                .into();
            let [mx, mz] = MAST;
            let tip = NODE * 0.5 + SEGMENT * f64::from(ARM) + HINGE;
            let [length, width] = kit::WING;
            for side in [1.0, -1.0] {
                let out_z = mz + side * (tip + (kit::WING_ROOT + width) * WING_TILT.cos());
                let up = layout.truss_y + (kit::WING_ROOT + width) * WING_TILT.sin() + 0.12;
                for x in [mx - length * 0.5, mx + length * 0.5] {
                    out.push([x, up, out_z]);
                }
            }
            out
        }
        other => {
            let collar = layout.end(false);
            let x = collar.x[0] + 0.6;
            let z = collar.centre[1] + if other == "red" { -0.9 } else { 0.9 };
            vec![[x, layout.top([x, z]) - 0.03, z]]
        }
    }
}

/// What stands on the tubes: the tanks on the hab's, sunk a few
/// centimetres so their saddles meet its curve, the whips on the bridge's,
/// the saddles under the truss, and the running lights, placed at the
/// identity.
fn roof_things(layout: &Layout) -> Vec<Instance> {
    let tank = TANKS
        .iter()
        .map(|[x, z]| layout.top([x + TANK[1] * 0.5, *z]))
        .fold(f64::INFINITY, f64::min);
    let whip = WHIPS
        .iter()
        .map(|spot| layout.top(*spot))
        .fold(f64::INFINITY, f64::min);
    let [tx, tz] = middle_of(&TANKS);
    let [wx, wz] = middle_of(&WHIPS);
    let [mx, mz] = MAST;
    vec![
        at("tanks", "station:tanks", Pose::at([tx, tank - 0.06, tz])),
        at("whips", "station:whips", Pose::at([wx, whip - 0.05, wz])),
        at(
            "saddles",
            "station:saddles",
            Pose::at([mx, layout.saddle, mz]),
        ),
        at("running-white", "station:running-white", Pose::default()),
        at("running-red", "station:running-red", Pose::default()),
        at("running-green", "station:running-green", Pose::default()),
    ]
}

/// The mast, the node, both arms of the truss and the wings at their ends.
fn truss(layout: &Layout) -> Vec<Instance> {
    let [mx, mz] = MAST;
    let (roof, truss_y) = (layout.saddle, layout.truss_y);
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
            Pose::at([mx, layout.mast_top, mz]),
        ),
        at("node", "station:truss-node", Pose::at([mx, truss_y, mz])),
    ];
    let start = NODE * 0.5;
    let end = start + SEGMENT * f64::from(ARM);
    for (side, turn, name) in [(1.0, DQuat::IDENTITY, "north"), (-1.0, south, "south")] {
        for k in 0..ARM {
            let z = mz + side * (start + SEGMENT * f64::from(k));
            out.push(at(
                &format!("truss-{name}-{k}"),
                "station:truss",
                Pose::at([mx, truss_y, z]).rotated(turn),
            ));
        }
        let tip = mz + side * end;
        out.push(at(
            &format!("mount-{name}"),
            "station:wing-mount",
            Pose::at([mx, truss_y, tip]).rotated(turn),
        ));
        out.push(at(
            &format!("wing-{name}"),
            "station:solar-wing",
            Pose::at([mx, truss_y, tip + side * HINGE])
                .rotated(turn * DQuat::from_rotation_x(-WING_TILT)),
        ));
    }
    out
}

/// The four radiators.
fn radiators(layout: &Layout) -> Vec<Instance> {
    let [mx, mz] = MAST;
    let south = DQuat::from_rotation_y(PI);
    // The radiators hang from arms under the truss's bottom chord: each
    // runs along the truss from its start and reaches back to it.
    let hang = layout.truss_y - TRUSS * 0.5 + 0.1;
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

/// The dish on its foot, riser and boom off the bridge's tube.
fn dish_instances(layout: &Layout) -> Vec<Instance> {
    let up = up();
    let roof = layout.top(DISH_FOOT) - 0.05;
    let start = boom_start(layout);
    let boom = boom(layout);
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

/// The port on the collar's west wall, out through the collar's cap, and
/// the shuttle docked to the port.
fn docked() -> Vec<Instance> {
    let wall = COLLAR[0][0] - super::hull::EXTERIOR_WALL;
    vec![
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

/// The exterior, placed at the identity in the chunk: the kit's equipment,
/// and the skin of every one of `sections`, [`super::skin`].
///
/// # Errors
///
/// A kit part, a skin or the building that refuses.
pub fn build(sections: &[Section]) -> Result<Option<Building>> {
    if !BUILT {
        return Ok(None);
    }
    let layout = Layout::of(sections)?;
    let mut builder = Building::builder(super::EXTERIOR);
    for part in parts(&layout)? {
        builder = builder.part(part);
    }
    for instance in instances(&layout) {
        builder = builder.instance(instance);
    }
    // The arboretum is a round module of its own and wears its own skin.
    for section in sections.iter().filter(|s| s.id != super::arboretum::ID) {
        let (part, placed) = super::skin::skin(section, sections)?;
        builder = builder.part(part);
        for instance in placed {
            builder = builder.instance(instance);
        }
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
    out.extend(
        super::skin::SLOTS
            .iter()
            .filter(|(slot, _)| *slot != "window-lit"),
    );
    out
}
